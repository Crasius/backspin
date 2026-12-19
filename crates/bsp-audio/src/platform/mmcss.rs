//! The MMCSS task of a capture thread.
//!
//! "Audio" rather than "Pro Audio": the capture streams run with a one-second WASAPI buffer, so
//! a late wake-up loses nothing, and the game's own audio and render threads keep the higher
//! class. MMCSS still lifts the capture thread above the recorder's below-normal priority, so a
//! loaded machine does not starve it (PL-07).

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows_core::w;

/// The calling thread's registration with MMCSS, reverted on drop. Not `Send` (the handle is
/// a raw pointer): it belongs to the thread that registered.
pub(crate) struct MmcssTask(HANDLE);

impl MmcssTask {
    /// Registers the calling thread as an "Audio" task; `None` when MMCSS refuses (the service
    /// is off), which is logged and costs only the priority boost.
    pub(crate) fn join_audio() -> Option<Self> {
        let mut index = 0_u32;
        // SAFETY: the task name is a static wide string, the index a valid local.
        let joined = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &raw mut index) };
        match joined {
            Ok(handle) => Some(Self(handle)),
            Err(error) => {
                tracing::warn!("MMCSS refused the audio capture thread: {error}");
                None
            }
        }
    }
}

impl Drop for MmcssTask {
    fn drop(&mut self) {
        // SAFETY: the handle came from AvSetMmThreadCharacteristicsW on this thread.
        if let Err(error) = unsafe { AvRevertMmThreadCharacteristics(self.0) } {
            tracing::warn!("leaving MMCSS failed: {error}");
        }
    }
}
