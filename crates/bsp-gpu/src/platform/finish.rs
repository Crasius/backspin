//! The tests' wait for the GPU: Windows sets an event once every command queued so far has
//! finished, so a test polls a result exactly once, after it is there. The product has no such
//! wait: its threads poll and never block on the GPU (PL-06).
#![expect(unsafe_code, reason = "a Win32 event that DXGI sets when the queued work is done")]

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Graphics::Dxgi::IDXGIDevice2;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::{Interface, Owned, PCWSTR};

use super::device::GpuDevice;

impl GpuDevice {
    /// Submits the queued commands and blocks until the GPU has run them all.
    pub(crate) fn finish(&self) {
        let dxgi: IDXGIDevice2 = self.device().cast().expect("a DXGI 1.2 device");
        // SAFETY: no security attributes, no name; auto-reset and unsignalled.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.expect("an event");
        // SAFETY: the handle was just created and has no other owner.
        let done = unsafe { Owned::new(handle) };
        // SAFETY: the event outlives the wait below, which ends only once DXGI has set it.
        unsafe { dxgi.EnqueueSetEvent(*done) }.expect("the GPU's end event");
        // SAFETY: a live event owned by `done`.
        let waited = unsafe { WaitForSingleObject(*done, INFINITE) };
        assert_eq!(waited, WAIT_OBJECT_0, "the wait for the GPU");
    }
}
