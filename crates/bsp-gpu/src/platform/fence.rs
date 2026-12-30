//! A wait for the card that ends with an event of Windows and holds nothing meanwhile: a mapping that
//! waits (`Map` without a flag) keeps the immediate context, and with it every other thread of the
//! device, until the card is done.
#![expect(unsafe_code, reason = "a D3D11 fence and the Win32 event it sets")]

use bsp_model::time::TimeSpan;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_FENCE_FLAG_NONE, ID3D11Device5, ID3D11DeviceContext4, ID3D11Fence,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, Owned, PCWSTR};

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};

/// How long the card may take for what was queued. Ours: Windows itself takes a card away that does not
/// answer for two seconds (`TdrDelay`), and a small picture is a matter of one.
pub(crate) const PATIENCE: TimeSpan = TimeSpan::from_secs(10);

/// A count the card raises as it gets there (module doc).
pub(crate) struct Fence {
    context: ID3D11DeviceContext4,
    count: ID3D11Fence,
    reached: Owned<HANDLE>,
    marks: u64,
}

// SAFETY: an event's handle is a number of the process and used on any thread; the interfaces are
// free-threaded, as those of `GpuDevice`.
unsafe impl Send for Fence {}

impl Fence {
    pub(crate) fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        let context = device.context().cast().context("QueryInterface(ID3D11DeviceContext4)")?;
        let maker: ID3D11Device5 =
            device.device().cast().context("QueryInterface(ID3D11Device5)")?;
        let mut fence: Option<ID3D11Fence> = None;
        // SAFETY: a valid device; the out pointer is a valid local.
        unsafe { maker.CreateFence(0, D3D11_FENCE_FLAG_NONE, &raw mut fence) }
            .context("CreateFence")?;
        // SAFETY: no security attributes, no name; auto-reset and unsignalled.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
        let handle = handle.context("CreateEventW")?;
        // SAFETY: the handle was just created and has no other owner.
        let reached = unsafe { Owned::new(handle) };
        Ok(Self { context, count: created("CreateFence", fence)?, reached, marks: 0 })
    }

    /// The mark the next [`Self::mark`] sets.
    pub(crate) fn next(&self) -> u64 {
        self.marks + 1
    }

    /// Sets a mark behind everything queued so far, and sends all of it to the card.
    pub(crate) fn mark(&mut self, device: &GpuDevice) -> Result<u64, GpuError> {
        let mark = self.queue_mark()?;
        device.flush();
        Ok(mark)
    }

    /// Sets a mark behind everything queued so far, which reaches the card with the next flush.
    pub(crate) fn queue_mark(&mut self) -> Result<u64, GpuError> {
        self.marks += 1;
        // SAFETY: a fence of this context's device; the values only grow.
        unsafe { self.context.Signal(&self.count, self.marks) }.context("Signal")?;
        Ok(self.marks)
    }

    /// Waits until the card is past `mark`, for `patience` at most.
    pub(crate) fn wait(&self, mark: u64, patience: TimeSpan) -> Result<(), GpuError> {
        // SAFETY: a valid fence; the call only reads it.
        if unsafe { self.count.GetCompletedValue() } >= mark {
            return Ok(());
        }
        // SAFETY: a live event that `self` owns; it outlives the wait below, and a mark that comes
        // after the wait gave up sets it early for the next one, which looks at the count again.
        unsafe { self.count.SetEventOnCompletion(mark, *self.reached) }
            .context("SetEventOnCompletion")?;
        let patience = u32::try_from(patience.as_millis().max(1)).unwrap_or(u32::MAX - 1);
        // SAFETY: a live event owned by `self`.
        let waited = unsafe { WaitForSingleObject(*self.reached, patience) };
        if waited == WAIT_OBJECT_0 { Ok(()) } else { Err(GpuError::Missing("the card's answer")) }
    }
}
