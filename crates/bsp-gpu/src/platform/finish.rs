//! The tests' waits for the GPU, so a test reads a result exactly once, after it is there. The
//! product has no such wait: its threads poll and never block on the GPU (PL-06).
//!
//! [`GpuDevice::finish`] ends with the commands: Windows sets an event once the GPU ran them. The
//! driver may still refuse a `DO_NOT_WAIT` map of a staging copy at that point (seen on NVIDIA),
//! so a test that reads one waits on that copy itself, [`GpuDevice::finish_copy`].
#![expect(unsafe_code, reason = "a Win32 event that DXGI sets when the queued work is done")]

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, ID3D11Resource,
};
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
    /// Blocks until the CPU may read `staging`, a staging resource with a copy queued into it.
    pub(crate) fn finish_copy(&self, staging: &ID3D11Resource) {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a staging resource of this device, subresource 0, a CPU-readable map type and a
        // valid out pointer; without a flag the call returns once the copy is there.
        unsafe { self.context().Map(staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }
            .expect("the finished copy");
        // SAFETY: the resource was mapped above and nothing kept its pointer.
        unsafe { self.context().Unmap(staging, 0) };
    }
}
