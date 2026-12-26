//! The cadence probe (G3, `crate::evidence` module doc): one Windows.Graphics.Capture session on
//! the candidate's window that counts frame arrivals in 500 ms buckets and never reads a frame.
//!
//! - **Thread.** [`WgcProbe::start`] spawns a short-lived thread and returns at once; the thread
//!   makes the device and the session, counts for [`PROBE_SPAN`], hands the buckets over a
//!   channel and ends, releasing both. The watcher's scan never waits on the device or the
//!   session; it takes the result with [`WgcProbe::collect`] at a later scan. A cancel drops the
//!   channel, and the thread ends at once without a result.
//! - **Device.** A WARP device of its own (`D3D_DRIVER_TYPE_WARP`, [`DRIVER`]): WGC copies the
//!   window's content into the pool on the device the pool was made on, so a software device keeps
//!   the probe off the game's graphics card, and the arrivals are counted on WARP as on a
//!   hardware device (the parity test in `probe_tests.rs`). The pipeline's device belongs
//!   to a running game (PL-06) and is never used.
//! - **Pool.** A frame pool of 64 x 64 pixels and two buffers: WGC delivers a frame whenever the
//!   window's content changes and crops it to the pool, so the copy into the pool stays tiny
//!   whatever the window's size.
//! - **Counting.** The callback takes the frame, adds one to the bucket of its
//!   `SystemRelativeTime` since the start (QPC, as the frames are stamped) and closes it at once.
//!   Frames after the sixth bucket are dropped uncounted. The cursor is off, and the border too
//!   when the user allowed borderless capture (`wgc` module).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

use bsp_model::time::{Clock, QpcClock, Timestamp};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureSession};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{E_POINTER, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::core::{Error, IInspectable, Ref};

use super::wgc::{api, borderless_access, create_item, winrt_device};
use crate::evidence::rule::{BUCKET_SPAN, BUCKETS, PROBE_SPAN};
use crate::evidence::{CadenceProbe, Probed};
use crate::session::{BorderAccess, CaptureError, CaptureTarget};

/// The side of the probe's frame pool, in pixels (module doc, Pool).
const POOL_SIDE: i32 = 64;
/// The probe's device (module doc, Device).
const DRIVER: D3D_DRIVER_TYPE = D3D_DRIVER_TYPE_WARP;
/// How long after the last bucket the thread still waits for frames in flight (our own number).
const MARGIN_MS: u64 = 100;

/// The arrivals of one probe.
struct Counts {
    start: Timestamp,
    buckets: [AtomicU32; BUCKETS],
    #[cfg(test)]
    heard: Option<Sender<Heard>>,
}

/// What a test's probe tells while it counts.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    /// The capture session runs.
    Open,
    /// A frame arrived, in the bucket of this index; past the last one it was not counted.
    Arrival(usize),
}

impl Counts {
    fn new(start: Timestamp) -> Self {
        Self {
            start,
            buckets: std::array::from_fn(|_| AtomicU32::new(0)),
            #[cfg(test)]
            heard: None,
        }
    }

    fn arrive(&self, at: Timestamp) {
        let since = at.since(self.start);
        if since.is_negative() {
            return;
        }
        let index = usize::try_from(since.as_hns() / BUCKET_SPAN.as_hns()).unwrap_or(usize::MAX);
        if let Some(bucket) = self.buckets.get(index) {
            bucket.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(test)]
        self.tell(Heard::Arrival(index));
    }

    #[cfg(test)]
    fn tell(&self, heard: Heard) {
        if let Some(listener) = &self.heard {
            // A test that heard enough is gone.
            let _enough = listener.send(heard);
        }
    }

    fn read(&self) -> [u32; BUCKETS] {
        std::array::from_fn(|i| self.buckets.get(i).map_or(0, |b| b.load(Ordering::Relaxed)))
    }
}

/// One running probe session.
struct Run {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    token: i64,
    counts: Arc<Counts>,
    /// Kept alive for the pool; released after it.
    _device: ID3D11Device,
}

impl Run {
    fn start(hwnd: isize, driver: D3D_DRIVER_TYPE, counts: Counts) -> Result<Self, CaptureError> {
        let device = device_of(driver)?;
        let winrt = winrt_device(&device)?;
        let item = create_item(CaptureTarget::Window(hwnd))?;
        let side = SizeInt32 { Width: POOL_SIDE, Height: POOL_SIDE };
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, format, 2, side)
            .map_err(api("Direct3D11CaptureFramePool::CreateFreeThreaded"))?;
        let session = pool.CreateCaptureSession(&item).map_err(api("CreateCaptureSession"))?;
        // Both are cosmetic for a probe that never shows a frame.
        let _cursor_stays = session.SetIsCursorCaptureEnabled(false);
        if borderless_access() == BorderAccess::Allowed {
            let _border_stays = session.SetIsBorderRequired(false);
        }
        let counts = Arc::new(Counts { start: QpcClock.now(), ..counts });
        let counted = Arc::clone(&counts);
        let handler = TypedEventHandler::new(
            move |pool: Ref<Direct3D11CaptureFramePool>, _: Ref<IInspectable>| {
                if let Some(pool) = pool.as_ref()
                    && let Ok(frame) = pool.TryGetNextFrame()
                {
                    if let Ok(time) = frame.SystemRelativeTime() {
                        counted.arrive(Timestamp::from_hns(time.Duration));
                    }
                    // A buffer that does not close stays the pool's; the count is what matters.
                    let _closed = frame.Close();
                }
                Ok(())
            },
        );
        let token = pool.FrameArrived(&handler).map_err(api("FrameArrived"))?;
        let run = Self { pool, session, token, counts, _device: device };
        run.session.StartCapture().map_err(api("StartCapture"))?;
        Ok(run)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Drop has nobody to tell; the counts are read before.
        let _unhooked = self.pool.RemoveFrameArrived(self.token);
        let _closed = self.session.Close().and(self.pool.Close());
    }
}

/// A D3D11 device of `driver` on no particular adapter (module doc, Device).
fn device_of(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device, CaptureError> {
    let mut device = None;
    // SAFETY: the out pointer is a valid local; no adapter is passed, as WARP and hardware ask.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )
    }
    .map_err(api("D3D11CreateDevice"))?;
    device.ok_or_else(|| api("D3D11CreateDevice")(Error::from(E_POINTER)))
}

/// The body of a probe's thread (module doc, Thread): counts for `span`, or until `end` says so
/// without one; `None` when it was cancelled.
fn probe(
    hwnd: isize,
    driver: D3D_DRIVER_TYPE,
    counts: Counts,
    span: Option<Duration>,
    end: &Receiver<()>,
) -> Option<Probed> {
    let Ok(run) = Run::start(hwnd, driver, counts) else { return Some(Probed::Failed) };
    #[cfg(test)]
    run.counts.tell(Heard::Open);
    let ended = match span {
        Some(span) => end.recv_timeout(span),
        None => end.recv().map_err(RecvTimeoutError::from),
    };
    match ended {
        Ok(()) | Err(RecvTimeoutError::Timeout) => Some(Probed::Counted(run.counts.read())),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

/// A probe running on its thread.
struct Running {
    result: Receiver<Probed>,
    /// Dropped to cancel it; a message ends a count without a span.
    #[cfg_attr(not(test), expect(dead_code, reason = "the product's probe only drops it"))]
    end: Sender<()>,
}

/// The platform's [`CadenceProbe`] (module doc).
pub(crate) struct WgcProbe {
    driver: D3D_DRIVER_TYPE,
    /// How long it counts; a test's probe has none and counts until it is told to end.
    span: Option<Duration>,
    running: Option<Running>,
    #[cfg(test)]
    heard: Option<Sender<Heard>>,
}

impl Default for WgcProbe {
    fn default() -> Self {
        let span = u64::try_from(PROBE_SPAN.as_millis()).unwrap_or(0) + MARGIN_MS;
        Self {
            driver: DRIVER,
            span: Some(Duration::from_millis(span)),
            running: None,
            #[cfg(test)]
            heard: None,
        }
    }
}

impl WgcProbe {
    /// Blocks until the running probe ended, for a caller with a thread of its own for it
    /// (`crate::proof`); the watcher's scans take the result with [`WgcProbe::collect`].
    pub(crate) fn wait(&mut self) -> Probed {
        let Some(running) = self.running.take() else { return Probed::Failed };
        running.result.recv().unwrap_or(Probed::Failed)
    }
}

impl CadenceProbe for WgcProbe {
    fn start(&mut self, hwnd: isize) -> bool {
        self.cancel();
        let (result, results) = mpsc::channel();
        let (end, ended) = mpsc::channel();
        let (driver, span) = (self.driver, self.span);
        let counts = Counts::new(QpcClock.now());
        #[cfg(test)]
        let counts = Counts { heard: self.heard.take(), ..counts };
        let spawned =
            std::thread::Builder::new().name("bsp-cadence-probe".into()).spawn(move || {
                if let Some(probed) = probe(hwnd, driver, counts, span, &ended) {
                    // The receiver is gone when the probe was dropped meanwhile.
                    let _unheard = result.send(probed);
                }
            });
        if spawned.is_err() {
            return false;
        }
        self.running = Some(Running { result: results, end });
        true
    }

    fn collect(&mut self) -> Probed {
        let Some(running) = &self.running else { return Probed::Failed };
        let probed = match running.result.try_recv() {
            Ok(probed) => probed,
            Err(TryRecvError::Empty) => return Probed::Running,
            Err(TryRecvError::Disconnected) => Probed::Failed,
        };
        self.running = None;
        probed
    }

    fn cancel(&mut self) {
        self.running = None;
    }
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
