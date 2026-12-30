//! The device's immediate context held by one thread for calls that belong together
//! ([`GpuDevice::hold`](super::GpuDevice::hold)).
//!
//! **Whoever holds it runs at normal priority.** The library's pictures are made on threads one
//! step below normal, on the device the window draws with. On a processor others keep busy such a
//! thread gets no turn, also not in the middle of its calls, and Windows does not know that the
//! window waits for it: a critical section passes no priority on. Then the window stands for as
//! long as the worker does: 2 to 4 waits of more than 10 ms in 20 s on one full processor, the
//! worst of 32 to 582 ms; none above 4 ms once the holder went up \[measured\]. So a thread below
//! normal goes up before it asks and back once it let go. That is
//! under a millisecond at a time, 4 to 26 ms for the first picture of a new decoder; everything
//! else it does stays below. A thread in background mode has none of the priorities that can be
//! given back, and keeps its own.

use std::marker::PhantomData;

use windows::Win32::Graphics::Direct3D11::ID3D11Multithread;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY,
    THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL,
};

/// The device's immediate context, held by one thread until this drops (module doc).
pub struct Hold<'a> {
    section: &'a ID3D11Multithread,
    /// Goes after the section was left.
    _turn: Turn,
}

impl<'a> Hold<'a> {
    pub(super) fn of(section: &'a ID3D11Multithread) -> Self {
        let turn = Turn::take();
        // SAFETY: a valid interface; the drop leaves the section once, on this thread.
        unsafe { section.Enter() };
        Self { section, _turn: turn }
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        // SAFETY: `Hold::of` entered the section on this thread, which a `Hold` does not leave: its
        // `Turn` is not `Send`.
        unsafe { self.section.Leave() };
    }
}

/// The calling thread at normal priority at least, and the lower one it has without that.
struct Turn(Option<THREAD_PRIORITY>, PhantomData<*const ()>);

impl Turn {
    fn take() -> Self {
        let own = priority();
        let is_low = [THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_LOWEST].contains(&own);
        Self((is_low && set(THREAD_PRIORITY_NORMAL)).then_some(own), PhantomData)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(own) = self.0 {
            // One that stays at normal works on, only no longer below the others.
            let _went_back = set(own);
        }
    }
}

/// The calling thread's priority within its process's class.
fn priority() -> THREAD_PRIORITY {
    // SAFETY: takes no arguments and returns a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: reads the calling thread's priority only.
    THREAD_PRIORITY(unsafe { GetThreadPriority(thread) })
}

/// Gives the calling thread `to`; whether it has it.
fn set(to: THREAD_PRIORITY) -> bool {
    // SAFETY: as in `priority`.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: changes the calling thread's priority only.
    unsafe { SetThreadPriority(thread, to) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::display::software_device;

    #[test]
    fn a_thread_below_the_others_is_among_them_for_as_long_as_it_holds_the_device() {
        let device = software_device().expect("Windows' software device");
        let own = std::thread::spawn(move || {
            let mut own = Vec::new();
            for low in [THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_LOWEST] {
                assert!(set(low));
                let outer = device.hold();
                let inner = device.hold();
                own.push(priority());
                drop(inner);
                own.push(priority());
                drop(outer);
                own.push(priority());
            }
            own
        });
        let (up, low) = (THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_LOWEST);
        let expected = [up, up, THREAD_PRIORITY_BELOW_NORMAL, up, up, low];
        assert_eq!(own.join().expect("the thread ends"), expected);
    }

    #[test]
    fn a_thread_above_the_others_stays_there() {
        let device = software_device().expect("Windows' software device");
        let above = windows::Win32::System::Threading::THREAD_PRIORITY_ABOVE_NORMAL;
        let own = std::thread::spawn(move || {
            assert!(set(above));
            let held = device.hold();
            let during = priority();
            drop(held);
            (during, priority())
        });
        assert_eq!(own.join().expect("the thread ends"), (above, above));
    }
}
