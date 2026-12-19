//! How a transfer waits and learns that it must stop.
//!
//! A transfer waits in two places: the token bucket holds the bytes back ([`crate::pace`]), and
//! a failure that may pass is tried again after a pause (`crate::transfer::retry`). Both waits
//! end at once when the user pauses, the module is switched off or a game starts, so they go
//! through one seam, [`Wait`]:
//!
//! - [`StopSignal`] in the uploader and the app: a flag under a mutex with a condition
//!   variable, so a wait costs no wake-up until its time is up or the stop comes.
//! - `ClockWait` in tests: it moves the manual clock forward instead of sleeping, so a test of
//!   a 30-minute back-off runs in microseconds (RS-TEST-06).
//!
//! A stop does not reach a thread blocked in a socket; [`crate::Target::hang_up`] closes the
//! target's connections for that.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use bsp_model::time::TimeSpan;

/// The waits of a transfer (module doc).
pub trait Wait: Send + Sync {
    /// Waits `span`, or less when the stop comes. `true` when the transfer must stop.
    fn wait(&self, span: TimeSpan) -> bool;
    /// Whether the transfer must stop, without waiting.
    fn stopped(&self) -> bool;
}

/// The stop of the transfers of one thread, set from another (module doc).
#[derive(Debug, Default)]
pub struct StopSignal {
    stopped: Mutex<bool>,
    wake: Condvar,
}

impl StopSignal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ends every wait and makes every later one return at once.
    pub fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }

    /// Lets transfers run again after a stop.
    pub fn reset(&self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = false;
    }
}

impl Wait for StopSignal {
    fn wait(&self, span: TimeSpan) -> bool {
        let hns = u64::try_from(span.as_hns()).unwrap_or(0);
        let timeout = Duration::from_nanos(hns.saturating_mul(100));
        let stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        // A poisoned lock means another thread panicked while it set the flag; the flag is a
        // bool, so its value is whole either way.
        let (stopped, _timed_out) = self
            .wake
            .wait_timeout_while(stopped, timeout, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        *stopped
    }

    fn stopped(&self) -> bool {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use clock_wait::ClockWait;

#[cfg(any(test, feature = "test-support"))]
mod clock_wait {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use bsp_model::time::{ManualClock, TimeSpan};

    use super::Wait;

    /// A [`Wait`] for tests: a wait moves the manual clock and returns, and the waits are kept
    /// for the test to read.
    #[derive(Debug)]
    pub struct ClockWait {
        clock: ManualClock,
        stopped: AtomicBool,
        waits: Mutex<Vec<TimeSpan>>,
    }

    impl ClockWait {
        pub fn new(clock: ManualClock) -> Self {
            Self { clock, stopped: AtomicBool::new(false), waits: Mutex::new(Vec::new()) }
        }

        pub fn stop(&self) {
            self.stopped.store(true, Ordering::SeqCst);
        }

        /// Lets transfers run again after a stop.
        pub fn reset(&self) {
            self.stopped.store(false, Ordering::SeqCst);
        }

        /// Every wait so far, in order.
        pub fn waits(&self) -> Vec<TimeSpan> {
            self.waits.lock().expect("no test panics while it holds the list").clone()
        }
    }

    impl Wait for ClockWait {
        fn wait(&self, span: TimeSpan) -> bool {
            if self.stopped() {
                return true;
            }
            self.clock.advance(span);
            self.waits.lock().expect("no test panics while it holds the list").push(span);
            self.stopped()
        }

        fn stopped(&self) -> bool {
            self.stopped.load(Ordering::SeqCst)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_stop_ends_a_wait_in_flight_and_every_later_one() {
        let _watchdog = bsp_testkit::Watchdog::new("stop_ends_wait", Duration::from_secs(20));
        let signal = Arc::new(StopSignal::new());
        assert!(!signal.wait(TimeSpan::from_millis(1)), "time up, no stop");
        let waiter = {
            let signal = Arc::clone(&signal);
            std::thread::spawn(move || signal.wait(TimeSpan::from_secs(3600)))
        };
        signal.stop();
        assert!(waiter.join().unwrap(), "the hour-long wait ended with the stop");
        assert!(signal.wait(TimeSpan::from_secs(3600)) && signal.stopped());
        signal.reset();
        assert!(!signal.stopped());
    }
}
