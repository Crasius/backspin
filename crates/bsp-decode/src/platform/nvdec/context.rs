//! The CUDA context the decoder, its frames and the GL interop share: the primary context of one
//! device, retained while any of them lives.
//!
//! - **The primary context**, not one of our own: NVIDIA's guide recommends as few contexts as
//!   possible shared across decode sessions \[docs: NVDEC programming guide\], and the editor's
//!   player and the library's hover preview then share one. The driver counts the retains; the
//!   context goes with the last release (UM-02).
//! - **Letting go, off the UI thread and a little later.** A dropped [`Context`] hands its release
//!   to the keeper thread, which releases it once no other release came for [`LINGER`]. Ending a
//!   context and making one each took tens of milliseconds on an RTX 5090 (measured by the
//!   probe): released where it dropped, the
//!   last frame of a closed clip cost the UI thread several frames at 165 Hz, and the next clip
//!   waited for a new context.
//!   Within [`LINGER`] a clip that opens finds the context alive. While it lives the context
//!   holds about 480 MB of private bytes and video memory each (the same measurement), so it
//!   goes once no clip has needed it for that long.
//! - **Blocking sync:** before the first retain the context is set to sleep while it waits for
//!   the GPU (`CU_CTX_SCHED_BLOCKING_SYNC`) instead of spinning a core through each decode. The
//!   flag only takes on a context that is not active yet; otherwise the earlier setting stays.
//! - **Which device:** the CUDA device of the adapter the process decodes on (`crate::gpu`),
//!   which `cuD3D11GetDevice` names from its DXGI interface ([`device_of`]); never a
//!   device ordinal of CUDA's own order, which need not be DXGI's.
//! - **Threads:** the decode thread and the UI thread both make the context current around their
//!   calls ([`Context::current`]); the CUDA driver API takes calls on one context from several
//!   threads \[docs: CUDA driver API, Context Management\].

use std::ffi::c_void;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SendError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(feature = "test-support")]
use std::thread::JoinHandle;
use std::time::Duration;

use super::cuda_sys::{CU_CTX_SCHED_BLOCKING_SYNC, CUDA_SUCCESS, CuContext, CuDevice, CuResult};
use super::library::{Api, LoadError, api};

/// How long the keeper holds released contexts after the last release came (module doc, Letting
/// go). Our own number: longer than the step from a closed clip to the next card's rest (0.15 s,
/// `ui_library`'s hover rest) and its click, short against the half gigabyte a context holds.
pub(crate) const LINGER: Duration = Duration::from_secs(5);

/// The keeper thread's mailbox and the thread, made with the first release.
static KEEPER: Mutex<Option<Keeper>> = Mutex::new(None);

struct Keeper {
    mailbox: Sender<Release>,
    /// Joined only by [`release_kept`]; a shipped build lets the thread run detached.
    #[cfg(feature = "test-support")]
    thread: JoinHandle<()>,
}

/// The CUDA device of the DXGI adapter `adapter` (an `IDXGIAdapter*`; module doc, Which device).
pub(crate) fn device_of(adapter: *mut c_void) -> Result<CuDevice, ContextError> {
    let api = api().map_err(ContextError::Load)?;
    let mut device = 0;
    // SAFETY: `adapter` is a live DXGI adapter the caller holds through the call; the pointer
    // is a live local the call writes.
    let status = unsafe { (api.d3d11_get_device)(&raw mut device, adapter) };
    check("cuD3D11GetDevice", status).map_err(ContextError::Cuda)?;
    Ok(device)
}

/// A failed CUDA or NVDEC call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CudaError {
    pub call: &'static str,
    pub code: CuResult,
}

impl std::fmt::Display for CudaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} failed with CUresult {}", self.call, self.code)
    }
}

/// `Ok` for `CUDA_SUCCESS`, the call's error otherwise.
pub(crate) fn check(call: &'static str, code: CuResult) -> Result<(), CudaError> {
    if code == CUDA_SUCCESS { Ok(()) } else { Err(CudaError { call, code }) }
}

/// Why a context could not be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContextError {
    Load(LoadError),
    Cuda(CudaError),
}

/// A retained primary context (module doc).
pub(crate) struct Context {
    api: &'static Api,
    device: CuDevice,
    raw: CuContext,
}

// SAFETY: a CUDA context is a driver object that any thread may make current and call into
// (module doc, Threads); `Context` only hands the handle to driver calls.
unsafe impl Send for Context {}
// SAFETY: as above; no method mutates the handle.
unsafe impl Sync for Context {}

impl Context {
    /// Retains the primary context of `device` ([`device_of`]).
    pub(crate) fn retain(device: CuDevice) -> Result<Arc<Self>, ContextError> {
        let api = api().map_err(ContextError::Load)?;
        // SAFETY: `device` is a valid ordinal; the call fails harmlessly once the context is
        // active (module doc, Blocking sync).
        let status = unsafe { (api.primary_ctx_set_flags)(device, CU_CTX_SCHED_BLOCKING_SYNC) };
        if status != CUDA_SUCCESS {
            tracing::debug!(status, "decode: CUDA context flags kept");
        }
        let mut raw = std::ptr::null_mut();
        // SAFETY: `device` is valid and the pointer a live local; the retain is released once in
        // `drop`.
        let status = unsafe { (api.primary_ctx_retain)(&raw mut raw, device) };
        check("cuDevicePrimaryCtxRetain", status).map_err(ContextError::Cuda)?;
        Ok(Arc::new(Self { api, device, raw }))
    }

    pub(crate) fn device(&self) -> CuDevice {
        self.device
    }

    /// The device's name as the driver gives it (`NVIDIA GeForce RTX 5090`).
    pub(crate) fn name(&self) -> Result<String, CudaError> {
        let mut name = [0_u8; 128];
        let len = i32::try_from(name.len()).unwrap_or(0);
        // SAFETY: the buffer holds `len` bytes, which the call fills with a NUL-terminated name.
        let status =
            unsafe { (self.api.device_get_name)(name.as_mut_ptr().cast(), len, self.device) };
        check("cuDeviceGetName", status)?;
        let end = name.iter().position(|byte| *byte == 0).unwrap_or(name.len());
        Ok(String::from_utf8_lossy(&name[..end]).trim().to_owned())
    }

    /// Makes the context current on this thread until the guard drops.
    pub(crate) fn current(&self) -> Result<Current<'_>, CudaError> {
        // SAFETY: `raw` is a retained context; the guard pops it again.
        let status = unsafe { (self.api.ctx_push_current)(self.raw) };
        check("cuCtxPushCurrent", status)?;
        Ok(Current { context: self })
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        release_later(Release { api: self.api, device: self.device });
    }
}

/// One retain of a device's primary context, to be released.
struct Release {
    api: &'static Api,
    device: CuDevice,
}

impl Release {
    fn now(self) {
        // SAFETY: each `Release` stands for exactly one retain of the device's primary context
        // (made by `Context::retain`, handed over by its drop), released here once.
        let status = unsafe { (self.api.primary_ctx_release)(self.device) };
        if let Err(error) = check("cuDevicePrimaryCtxRelease", status) {
            tracing::warn!(%error, "decode: CUDA context not released");
        }
    }
}

/// Hands `release` to the keeper thread (module doc, Letting go); without a keeper thread it
/// runs at once.
fn release_later(release: Release) {
    let mut keeper = KEEPER.lock().unwrap_or_else(PoisonError::into_inner);
    let release = match keeper.as_ref() {
        Some(Keeper { mailbox, .. }) => match mailbox.send(release) {
            Ok(()) => return,
            Err(SendError(release)) => release,
        },
        None => release,
    };
    let (mailbox, inbox) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("decode-cuda-keeper".to_owned())
        .spawn(move || keep(&inbox, LINGER, Release::now));
    match spawned {
        Ok(thread) => {
            // The receiver lives in the new thread, so this send cannot fail.
            let _sent = mailbox.send(release);
            #[cfg(not(feature = "test-support"))]
            drop(thread);
            *keeper = Some(Keeper {
                mailbox,
                #[cfg(feature = "test-support")]
                thread,
            });
        }
        Err(error) => {
            tracing::warn!(%error, "decode: no CUDA keeper thread, the context goes at once");
            release.now();
        }
    }
}

/// Releases what the keeper holds now and waits until it did: its mailbox closes, so it lets go
/// of everything and ends; the next release starts a new one. A seam for the measurement of a
/// cold start (`test_support::release_kept_context`), which then needs no wait for [`LINGER`].
#[cfg(feature = "test-support")]
pub(crate) fn release_kept() {
    let taken = KEEPER.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(Keeper { mailbox, thread }) = taken {
        drop(mailbox);
        if thread.join().is_err() {
            tracing::warn!("decode: the CUDA keeper thread panicked");
        }
    }
}

/// The keeper thread: holds what it gets until nothing came for `linger`, then hands it all to
/// `release`; it sleeps on its mailbox while it holds nothing, and lets go of what it holds when
/// the mailbox closes.
fn keep<R>(inbox: &Receiver<R>, linger: Duration, mut release: impl FnMut(R)) {
    let mut held = Vec::new();
    loop {
        let next = if held.is_empty() {
            inbox.recv().map_err(|_closed| RecvTimeoutError::Disconnected)
        } else {
            inbox.recv_timeout(linger)
        };
        match next {
            Ok(item) => held.push(item),
            Err(RecvTimeoutError::Timeout) => held.drain(..).for_each(&mut release),
            Err(RecvTimeoutError::Disconnected) => {
                held.drain(..).for_each(&mut release);
                return;
            }
        }
    }
}

/// The context made current on this thread; popped on drop.
pub(crate) struct Current<'a> {
    context: &'a Context,
}

impl Current<'_> {
    pub(crate) fn api(&self) -> &'static Api {
        self.context.api
    }
}

impl Drop for Current<'_> {
    fn drop(&mut self) {
        let mut popped = std::ptr::null_mut();
        // SAFETY: the guard pushed this context on this thread; the pointer is a live local.
        let status = unsafe { (self.context.api.ctx_pop_current)(&raw mut popped) };
        if let Err(error) = check("cuCtxPopCurrent", status) {
            tracing::warn!(%error, "decode: CUDA context left current");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::keep;

    /// The hang guard of the keeper's answer.
    const WATCHDOG: Duration = Duration::from_secs(10);

    /// Every release the keeper gets goes exactly once: what it held when the linger ran out,
    /// and what it still held when its mailbox closed, however long the linger.
    #[test]
    fn the_keeper_lets_every_release_go_once() {
        let (mailbox, inbox) = mpsc::channel();
        let (done, released) = mpsc::channel();
        let keeper = std::thread::spawn(move || {
            keep(&inbox, Duration::ZERO, |item: u32| done.send(item).unwrap());
        });
        mailbox.send(1).unwrap();
        assert_eq!(released.recv_timeout(WATCHDOG), Ok(1), "once nothing else came");
        mailbox.send(2).unwrap();
        drop(mailbox);
        keeper.join().unwrap();
        assert_eq!(released.iter().collect::<Vec<_>>(), [2], "the rest when the mailbox closed");
        let (mailbox, inbox) = mpsc::channel();
        for item in [3, 4] {
            mailbox.send(item).unwrap();
        }
        drop(mailbox);
        let mut gone = Vec::new();
        keep(&inbox, Duration::from_secs(3600), |item: u32| gone.push(item));
        assert_eq!(gone, [3, 4], "held through a linger that never ran out");
    }
}
