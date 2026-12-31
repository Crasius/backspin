//! The calling thread's priority raised for calls that others wait for ([`Turn`]).
//!
//! On a processor others keep busy, a thread that stands below them gets no turn, also not in the middle
//! of a call. Whoever waits for that call then waits for as long, and Windows does not know it: no lock it
//! would pass a priority on for lies between the two. So the thread goes up before such calls and back
//! after them, in one of two steps:
//!
//! - [`Turn::among_others`], for what our own threads wait for: at normal priority at least.
//! - [`Turn::before_others`], for what the whole desktop waits for: before every thread of an ordinary
//!   program, whatever class its process has. Only for calls of about a millisecond that come seldom.
//!
//! A thread in background mode has none of the priorities that can be given back, and keeps its own.

use std::marker::PhantomData;

use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY,
    THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_HIGHEST,
    THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL,
};

/// The calling thread at a higher priority until this drops, and the one it has without that.
pub struct Turn(Option<THREAD_PRIORITY>, PhantomData<*const ()>);

impl Turn {
    /// At normal priority at least.
    pub fn among_others() -> Self {
        Self::take(THREAD_PRIORITY_NORMAL)
    }

    /// Before the threads of all ordinary programs (module doc).
    pub fn before_others() -> Self {
        Self::take(THREAD_PRIORITY_TIME_CRITICAL)
    }

    fn take(least: THREAD_PRIORITY) -> Self {
        let own = priority();
        let is_lower = STEPS.contains(&own) && own.0 < least.0;
        Self((is_lower && set(least)).then_some(own), PhantomData)
    }

    /// The calling thread's priority within its process's class.
    #[cfg(feature = "test-support")]
    pub fn now() -> i32 {
        priority().0
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(own) = self.0 {
            // One that stays above works on, only with a priority it should not have.
            let _went_back = set(own);
        }
    }
}

/// The priorities a thread of ours can have and be given back.
const STEPS: [THREAD_PRIORITY; 5] = [
    THREAD_PRIORITY_LOWEST,
    THREAD_PRIORITY_BELOW_NORMAL,
    THREAD_PRIORITY_NORMAL,
    THREAD_PRIORITY_ABOVE_NORMAL,
    THREAD_PRIORITY_HIGHEST,
];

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

    /// The priorities a thread that has `own` runs at: before, while and after it has the turn of `take`.
    fn around(own: THREAD_PRIORITY, take: fn() -> Turn) -> [THREAD_PRIORITY; 3] {
        let thread = std::thread::spawn(move || {
            assert!(set(own));
            let before = priority();
            let turn = take();
            let during = priority();
            drop(turn);
            [before, during, priority()]
        });
        thread.join().expect("the thread ends")
    }

    #[test]
    fn a_thread_goes_up_for_its_turn_and_back_after_it_and_never_down() {
        let (low, normal) = (THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL);
        let (high, first) = (THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_TIME_CRITICAL);
        assert_eq!(around(low, Turn::among_others), [low, normal, low]);
        assert_eq!(around(high, Turn::among_others), [high; 3]);
        for own in STEPS {
            assert_eq!(around(own, Turn::before_others), [own, first, own]);
        }
        assert_eq!(around(first, Turn::before_others), [first; 3]);
    }

    #[test]
    fn a_thread_below_the_others_is_among_them_for_as_long_as_it_holds_the_device() {
        let device = software_device().expect("Windows' software device");
        let own = std::thread::spawn(move || {
            let mut own = Vec::new();
            for low in [THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_LOWEST] {
                assert!(set(low));
                let outer = device.hold();
                let first = Turn::before_others();
                let inner = device.hold();
                own.push(priority());
                drop(inner);
                own.push(priority());
                drop(first);
                own.push(priority());
                drop(outer);
                own.push(priority());
            }
            own
        });
        let (first, up) = (THREAD_PRIORITY_TIME_CRITICAL, THREAD_PRIORITY_NORMAL);
        let (below, low) = (THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_LOWEST);
        let expected = [first, first, up, below, first, first, up, low];
        assert_eq!(own.join().expect("the thread ends"), expected);
    }
}
