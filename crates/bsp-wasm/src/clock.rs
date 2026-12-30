//! The thread that counts while calls run, and only then.
//!
//! It is woken by the call that finds it asleep, and by no other: calls that follow each other
//! cost it nothing but the tick it waits for already. So an add-on that is asked sixty times a
//! second wakes it once per [`TICK`], and not a hundred and twenty times. It sleeps for good at the
//! first tick that finds no call.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, Thread};

use crate::TICK;

/// Ticks while at least one [`Running`] lives. Its thread starts with the first clock and stays
/// parked between calls; it is made once per engine and ends with the process.
#[derive(Clone)]
pub(crate) struct Clock {
    calls: Arc<Calls>,
    thread: Option<Thread>,
}

/// The calls that run, and whether the thread counts for them.
#[derive(Default)]
struct Calls {
    running: AtomicUsize,
    /// The thread has a time to wake at, so nobody needs to wake it.
    counts: AtomicBool,
}

/// A call that runs.
pub(crate) struct Running(Arc<Calls>);

impl Calls {
    /// One more call; whether the thread sleeps and has to be woken for it.
    fn enter(&self) -> bool {
        self.running.fetch_add(1, Ordering::SeqCst);
        !self.counts.swap(true, Ordering::SeqCst)
    }

    fn leave(&self) {
        self.running.fetch_sub(1, Ordering::SeqCst);
    }

    /// Whether the thread goes on counting after a tick. A call that comes while it says no either
    /// is seen here or finds that it does not count, and wakes it.
    fn goes_on(&self) -> bool {
        if self.running.load(Ordering::SeqCst) > 0 {
            return true;
        }
        self.counts.store(false, Ordering::SeqCst);
        self.running.load(Ordering::SeqCst) > 0 && !self.counts.swap(true, Ordering::SeqCst)
    }
}

impl Clock {
    pub(crate) fn new(tick: impl Fn() + Send + 'static) -> Self {
        let calls = Arc::<Calls>::default();
        let own = Arc::clone(&calls);
        let run = move || {
            loop {
                // A wake without a call is one more look.
                while !own.counts.load(Ordering::SeqCst) {
                    thread::park();
                }
                while own.goes_on() {
                    // A wake left from before ends it early, which is one tick more.
                    thread::park_timeout(TICK);
                    tick();
                }
            }
        };
        let thread = thread::Builder::new().name("bsp-wasm-clock".into()).stack_size(64 * 1024);
        // Without the thread nothing ends a call that hangs, which is no reason to run nothing.
        let thread = match thread.spawn(run) {
            Ok(own) => Some(own.thread().clone()),
            Err(error) => {
                tracing::error!(%error, "no clock: an add-on that hangs will not be ended");
                None
            }
        };
        Self { calls, thread }
    }

    pub(crate) fn enter(&self) -> Running {
        if self.calls.enter()
            && let Some(thread) = &self.thread
        {
            thread.unpark();
        }
        Running(Arc::clone(&self.calls))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_call_that_finds_it_asleep_wakes_it_and_it_sleeps_after_a_tick_without_one() {
        let calls = Calls::default();
        assert!(calls.enter(), "it slept");
        calls.leave();
        // One after the other, and two at once.
        for _ in 0..100 {
            assert!(!calls.enter());
            assert!(!calls.enter());
            calls.leave();
            calls.leave();
        }
        assert!(!calls.goes_on(), "no call runs at the tick");
        assert!(calls.enter(), "it sleeps again");
        assert!(calls.goes_on());
    }

    /// A call that never ends is counted for, however many short ones come and go beside it.
    #[test]
    fn it_goes_on_for_a_long_call_while_short_ones_come_and_go() {
        let calls = Calls::default();
        calls.enter();
        for _ in 0..100 {
            calls.enter();
            assert!(calls.goes_on());
            calls.leave();
            assert!(calls.goes_on());
        }
        calls.leave();
        assert!(!calls.goes_on());
    }
}
