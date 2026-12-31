//! A wait for the card that ends with an event of Windows and holds nothing meanwhile: a mapping that
//! waits (`Map` without a flag) keeps the immediate context, and with it every other thread of the
//! device, until the card is done.
//!
//! Whoever waits more than once keeps its [`Fence`]. What no mark tells is waited for in [`Fence::rest`]s:
//! the card's video decoder works beside the queue the marks stand in, so a driver may have no room for a
//! picture though every mark is reached. Asking it again at once would only keep the window's drawing off
//! the context.
#![expect(unsafe_code, reason = "a D3D11 fence and the Win32 event it sets")]

use std::time::Duration;

use bsp_model::time::{Clock, QpcClock, TimeSpan};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_FENCE_FLAG, D3D11_FENCE_FLAG_NONE, ID3D11Device5, ID3D11DeviceContext4, ID3D11Fence,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, Owned, PCWSTR};

use super::device::GpuDevice;
use crate::error::{CallContext, GpuError, created};

/// How long the card may take for what was queued. Ours: Windows itself takes a card away that does not
/// answer for two seconds (`TdrDelay`), and a small picture is a matter of one.
pub(crate) const PATIENCE: TimeSpan = TimeSpan::from_secs(10);
/// The wait between two questions no event answers. Ours: a card decodes a frame in a few of them.
const REST: Duration = Duration::from_millis(1);

/// A count the card raises as it gets there (module doc).
pub struct Fence {
    context: ID3D11DeviceContext4,
    count: ID3D11Fence,
    reached: Owned<HANDLE>,
    marks: u64,
}

// SAFETY: an event's handle is a number of the process and used on any thread; the interfaces are
// free-threaded, as those of `GpuDevice`.
unsafe impl Send for Fence {}

impl Fence {
    pub fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        let context = device.context().cast().context("QueryInterface(ID3D11DeviceContext4)")?;
        let count = Self::counting(device, D3D11_FENCE_FLAG_NONE)?;
        // SAFETY: no security attributes, no name; auto-reset and unsignalled.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) };
        let handle = handle.context("CreateEventW")?;
        // SAFETY: the handle was just created and has no other owner.
        let reached = unsafe { Owned::new(handle) };
        Ok(Self { context, count, reached, marks: 0 })
    }

    fn counting(device: &GpuDevice, flags: D3D11_FENCE_FLAG) -> Result<ID3D11Fence, GpuError> {
        let maker: ID3D11Device5 =
            device.device().cast().context("QueryInterface(ID3D11Device5)")?;
        let mut fence: Option<ID3D11Fence> = None;
        // SAFETY: a valid device; the out pointer is a valid local.
        unsafe { maker.CreateFence(0, flags, &raw mut fence) }.context("CreateFence")?;
        created("CreateFence", fence)
    }

    /// Waits until the card is past all that is queued on `device`, for `patience` at most: for a caller
    /// the driver has no room for yet.
    pub fn catch_up(&mut self, device: &GpuDevice, patience: TimeSpan) -> Result<(), GpuError> {
        let mark = self.mark(device)?;
        self.wait(mark, patience)
    }

    /// What was queued on `device` since the last call is one piece of work. Waits until the card has at
    /// most `most` of them to do, for `patience` at most: for a caller each of whose pieces keeps memory
    /// until it is done.
    pub fn follow(
        &mut self,
        device: &GpuDevice,
        most: u64,
        patience: TimeSpan,
    ) -> Result<(), GpuError> {
        let due = self.queue_mark()?.saturating_sub(most);
        if self.is_past(due) {
            return Ok(());
        }
        device.flush();
        self.wait(due, patience)
    }

    /// A short wait (module doc).
    pub fn rest() {
        #[expect(clippy::disallowed_methods, reason = "a decode or a still on its own thread")]
        std::thread::sleep(REST);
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

    fn is_past(&self, mark: u64) -> bool {
        // SAFETY: a valid fence; the call only reads it.
        unsafe { self.count.GetCompletedValue() >= mark }
    }

    /// Waits until the card is past `mark`, for `patience` at most.
    pub(crate) fn wait(&self, mark: u64, patience: TimeSpan) -> Result<(), GpuError> {
        let is_past = || self.is_past(mark);
        if is_past() {
            return Ok(());
        }
        // SAFETY: a live event that `self` owns; it outlives the wait below.
        unsafe { self.count.SetEventOnCompletion(mark, *self.reached) }
            .context("SetEventOnCompletion")?;
        until(&QpcClock, patience, is_past, |left| {
            let left = u32::try_from(left.as_millis().max(1)).unwrap_or(u32::MAX - 1);
            // SAFETY: a live event owned by `self`.
            let waited = unsafe { WaitForSingleObject(*self.reached, left) };
            waited == WAIT_OBJECT_0
        })
    }
}

/// Waits in `wakes` until `is_past`, for `patience` at most. A wake alone says nothing: a mark that is
/// reached after its wait gave up sets the event for the next one.
fn until(
    clock: &dyn Clock,
    patience: TimeSpan,
    is_past: impl Fn() -> bool,
    mut wakes: impl FnMut(TimeSpan) -> bool,
) -> Result<(), GpuError> {
    let started = clock.now();
    loop {
        let left = patience - clock.now().since(started);
        let has_woken = left > TimeSpan::ZERO && wakes(left);
        if is_past() {
            return Ok(());
        } else if !has_woken {
            return Err(GpuError::Missing("the card's answer"));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use bsp_model::time::{ManualClock, Timestamp, WallTime};
    use windows::Win32::Foundation::GENERIC_ALL;
    use windows::Win32::Graphics::Direct3D11::D3D11_FENCE_FLAG_SHARED;

    use super::*;
    use crate::platform::software_device;

    /// Keeps a device from its queue until it opens: that waits for a count of another device.
    struct Gate {
        context: ID3D11DeviceContext4,
        count: ID3D11Fence,
    }

    impl Gate {
        fn before(device: &GpuDevice) -> Self {
            let other = software_device().expect("Windows' software renderer");
            let count = Fence::counting(&other, D3D11_FENCE_FLAG_SHARED).expect("a fence");
            // SAFETY: a fence made to be shared; no security attributes, no name.
            let shared = unsafe { count.CreateSharedHandle(None, GENERIC_ALL.0, PCWSTR::null()) };
            // SAFETY: the call gives the caller a handle of its own to close.
            let shared = unsafe { Owned::new(shared.expect("a handle")) };
            let maker: ID3D11Device5 = device.device().cast().expect("a device of today");
            let mut own: Option<ID3D11Fence> = None;
            // SAFETY: a live handle of a fence; the out pointer is a valid local.
            unsafe { maker.OpenSharedFence(*shared, &raw mut own) }.expect("the same fence");
            let queue: ID3D11DeviceContext4 = device.context().cast().expect("a device of today");
            // SAFETY: a fence of this context's device.
            unsafe { queue.Wait(&own.expect("the same fence"), 1) }.expect("the queue waits");
            Self { context: other.context().cast().expect("a device of today"), count }
        }

        fn open(&self) {
            // SAFETY: a fence of this context's device.
            unsafe { self.context.Signal(&self.count, 1) }.expect("the count goes up");
            // SAFETY: a live context.
            unsafe { self.context.Flush() };
        }
    }

    /// Regression: on the way to a frame late in its group the driver got a hundred pictures at once, and
    /// kept a buffer for each.
    #[test]
    fn whoever_follows_the_card_has_no_more_than_so_many_pieces_before_it() {
        const MOST: u64 = 4;
        let device = software_device().expect("Windows' software renderer");
        let gate = Gate::before(&device);
        let (tell, told) = std::sync::mpsc::channel();
        let follower = std::thread::spawn(move || {
            let mut fence = Fence::new(&device).expect("a fence");
            for piece in 1..=20_u64 {
                tell.send(piece).expect("the test listens");
                fence.follow(&device, MOST, PATIENCE).expect("the card gets there");
                assert!(fence.is_past(piece.saturating_sub(MOST)), "piece {piece}");
            }
        });
        // The first ones are let through while the card stands.
        let first: Vec<_> = told.iter().take(5).collect();
        assert_eq!(first, [1, 2, 3, 4, MOST + 1]);
        gate.open();
        follower.join().expect("it followed");
    }

    #[test]
    fn a_wake_by_an_earlier_mark_ends_no_wait() {
        let clock = ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let second = TimeSpan::from_secs(1);
        let (count, wakes) = (Cell::new(0), Cell::new(0));
        // The event of the wait before comes first, then the card's.
        let wake = |left| {
            assert!(left > TimeSpan::ZERO && left <= PATIENCE);
            clock.advance(second);
            wakes.set(wakes.get() + 1);
            count.set(wakes.get() - 1);
            true
        };
        until(&clock, PATIENCE, || count.get() >= 1, wake).unwrap();
        assert_eq!(wakes.get(), 2);
        // Wakes that bring nothing do not lengthen it, and a timeout ends it.
        wakes.set(0);
        assert!(until(&clock, PATIENCE, || count.get() >= 50, wake).is_err());
        assert_eq!(wakes.get(), 10, "ten seconds");
        assert!(until(&clock, PATIENCE, || false, |_| false).is_err());
    }
}
