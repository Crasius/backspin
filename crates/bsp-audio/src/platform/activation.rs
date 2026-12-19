//! Process-loopback activation: an `IAudioClient` for the process tree of a PID, or for
//! everything but it, through `ActivateAudioInterfaceAsync` on
//! `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK` with `AUDIOCLIENT_ACTIVATION_PARAMS` (Windows 10 build
//! 20348 and later [docs: `AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS`]). The include-tree mode gives
//! the game track, the exclude-tree mode the other-apps track (crate doc, What is captured).
//!
//! - **Handler.** The completion handler is an agile COM object (`#[implement]` adds
//!   `IAgileObject` and the free-threaded marshaler by default). It signals an event the
//!   calling thread waits on, for at most [`ACTIVATION_TIMEOUT_MS`].
//! - **Parameters.** The handler owns the parameters and their `VT_BLOB` `PROPVARIANT`
//!   ([`ActivationBlob`]). Windows holds the handler until the operation is complete and
//!   released [docs: `ActivateAudioInterfaceAsync`, Remarks], and the docs do not say when
//!   mmdevapi reads the parameters, so they stay alive for every read, also when the wait times
//!   out and this side has long returned. The variant is never cleared.
//! - **Unavailable.** Every failure of the activation itself (the call, its result, the
//!   interface it hands back) is [`AudioError::LoopbackUnavailable`]: Microsoft documents no
//!   result for a Windows without the virtual device [docs: `ActivateAudioInterfaceAsync`, Return
//!   value], so none is singled out. Device loss keeps its own variant and a callback
//!   that never comes is [`AudioError::ActivationTimeout`]; both are transient, not unavailable.
//! - **Anti-cheat.** Nothing here opens or touches the target process: the PID only tells the
//!   audio engine whose streams to mix (AC-01, AC-02).

use std::mem::ManuallyDrop;
use std::sync::Arc;

use windows::Win32::Media::Audio::{
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IAudioClient, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
};
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows_core::{HRESULT, IUnknown, Interface};

use super::event::{Event, Reset};
use super::os_error;
use super::wasapi::LoopbackTree;
use crate::error::AudioError;

/// How long process-loopback activation may take before the open fails.
const ACTIVATION_TIMEOUT_MS: u32 = 5_000;

/// An unstarted, uninitialised loopback client of the tree of `pid`, or of all but it.
pub(super) fn activate_process_loopback(
    pid: u32,
    tree: LoopbackTree,
) -> Result<IAudioClient, AudioError> {
    let activation = ActivationBlob::new(loopback_params(pid, tree));
    let variant = activation.as_ptr();
    let done = Arc::new(Event::new(Reset::Manual)?);
    let handler = completion::handler(Arc::clone(&done), activation);
    // SAFETY: a static device path and the IID of IAudioClient. `variant` points into the
    // handler's ActivationBlob, and Windows holds the handler until the operation is complete
    // and released (ActivateAudioInterfaceAsync, Remarks), so every read mmdevapi makes of it
    // finds live memory, also after the wait below timed out. The handler is agile.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(variant),
            &handler,
        )
    }
    .map_err(unavailable("ActivateAudioInterfaceAsync"))?;
    if !done.wait(ACTIVATION_TIMEOUT_MS) {
        return Err(AudioError::ActivationTimeout(ACTIVATION_TIMEOUT_MS));
    }
    let mut result = HRESULT(0);
    let mut activated: Option<IUnknown> = None;
    // SAFETY: the operation completed; both out pointers are valid locals.
    unsafe { operation.GetActivateResult(&raw mut result, &raw mut activated) }
        .map_err(unavailable("GetActivateResult"))?;
    result.ok().map_err(unavailable("process loopback activation"))?;
    let unknown = activated.ok_or(AudioError::LoopbackUnavailable {
        call: "process loopback activation",
        hresult: 0x8000_4003,
    })?;
    unknown.cast().map_err(unavailable("QueryInterface(IAudioClient)"))
}

/// Maps a failed activation step to [`AudioError::LoopbackUnavailable`], device loss aside
/// (module doc, Unavailable).
fn unavailable(call: &'static str) -> impl Fn(windows_core::Error) -> AudioError {
    move |error| match os_error(call)(error) {
        AudioError::Os { call, hresult } => AudioError::LoopbackUnavailable { call, hresult },
        other => other,
    }
}

/// The completion handler, in a module of its own so the lint expectation covers only the
/// code `#[implement]` generates.
#[expect(
    clippy::ref_as_ptr,
    clippy::inline_always,
    reason = "the code windows-implement's #[implement] generates"
)]
mod completion {
    use std::sync::Arc;

    use windows::Win32::Media::Audio::{
        IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
        IActivateAudioInterfaceCompletionHandler_Impl,
    };
    use windows_core::{Ref, implement};

    use super::{ActivationBlob, Event};

    /// The completion handler of `ActivateAudioInterfaceAsync`: signals the waiting thread and
    /// owns the parameters the operation reads, so they live as long as Windows holds the handler.
    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct ActivationDone {
        done: Arc<Event>,
        _activation: ActivationBlob,
    }

    pub(super) fn handler(
        done: Arc<Event>,
        activation: ActivationBlob,
    ) -> IActivateAudioInterfaceCompletionHandler {
        ActivationDone { done, _activation: activation }.into()
    }

    impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationDone_Impl {
        fn ActivateCompleted(
            &self,
            _operation: Ref<IActivateAudioInterfaceAsyncOperation>,
        ) -> windows_core::Result<()> {
            self.done.set();
            Ok(())
        }
    }
}

/// The activation parameters of a loopback stream of the tree of `pid`, or of all but it.
fn loopback_params(pid: u32, tree: LoopbackTree) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    let mode = match tree {
        LoopbackTree::Include => PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        LoopbackTree::Exclude => PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    };
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: mode,
            },
        },
    }
}

/// The activation parameters and the `VT_BLOB` `PROPVARIANT` view of them that
/// `ActivateAudioInterfaceAsync` reads, in one heap block, so both keep their addresses when the
/// value moves into the completion handler. Read-only after [`ActivationBlob::new`], so the
/// thread-pool thread that may release the handler last can drop it.
///
/// The variant is never cleared: `windows` implements `Drop` for `PROPVARIANT` as
/// `PropVariantClear`, which would hand the blob pointer to `CoTaskMemFree` on top of Rust
/// freeing the block (`STATUS_HEAP_CORRUPTION`); `ManuallyDrop` keeps it a plain view.
struct ActivationBlob(Box<BlobParts>);

struct BlobParts {
    params: AUDIOCLIENT_ACTIVATION_PARAMS,
    /// Points at `params`.
    value: ManuallyDrop<PROPVARIANT>,
}

impl ActivationBlob {
    fn new(params: AUDIOCLIENT_ACTIVATION_PARAMS) -> Self {
        let empty = ManuallyDrop::new(PROPVARIANT::default());
        let mut parts = Box::new(BlobParts { params, value: empty });
        let size = u32::try_from(size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>()).unwrap_or(0);
        let blob = BLOB { cbSize: size, pBlobData: (&raw mut parts.params).cast() };
        parts.value = ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 { blob },
                }),
            },
        });
        Self(parts)
    }

    /// The variant for `ActivateAudioInterfaceAsync`; valid while the blob lives, wherever it
    /// moved.
    fn as_ptr(&self) -> *const PROPVARIANT {
        std::ptr::from_ref(&*self.0.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the activation variant used to be a plain `PROPVARIANT`, whose drop ran
    /// `PropVariantClear` and handed the stack address of the parameters to `CoTaskMemFree`; the
    /// process died with `STATUS_HEAP_CORRUPTION` right after every process-loopback activation.
    /// The blob now moves into the completion handler, so the variant must keep its address.
    #[test]
    fn the_activation_blob_keeps_its_variant_when_moved_and_drops_without_clearing_it() {
        let cases = [
            (LoopbackTree::Include, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE),
            (LoopbackTree::Exclude, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE),
        ];
        for (tree, mode) in cases {
            let blob = ActivationBlob::new(loopback_params(4242, tree));
            let variant = blob.as_ptr();
            let moved = Box::new(blob);
            assert_eq!(moved.as_ptr(), variant, "{tree:?}: the address passed to the call");
            let parts = &moved.0;
            // SAFETY: every PROPVARIANT starts with its tagged part.
            let tagged = unsafe { &parts.value.Anonymous.Anonymous };
            assert_eq!(tagged.vt, VT_BLOB, "{tree:?}");
            // SAFETY: the tag says the union holds a BLOB.
            let inner = unsafe { tagged.Anonymous.blob };
            assert_eq!(inner.cbSize, 12, "{tree:?}: sizeof(AUDIOCLIENT_ACTIVATION_PARAMS) in C");
            let params = std::ptr::from_ref(&parts.params).cast::<u8>();
            assert_eq!(inner.pBlobData.cast_const(), params, "{tree:?}: the blob is the params");
            let kind = parts.params.ActivationType;
            assert_eq!(kind, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, "{tree:?}");
            // SAFETY: a process-loopback activation holds the loopback parameters.
            let loopback = unsafe { parts.params.Anonymous.ProcessLoopbackParams };
            assert_eq!(loopback.TargetProcessId, 4242, "{tree:?}");
            assert_eq!(loopback.ProcessLoopbackMode, mode, "{tree:?}");
        } // Each blob drops here; a clearing drop would free its block twice.
    }
}
