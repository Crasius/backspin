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
//! # Whose time a wait follows
//! Every wait of this crate for the clock ([`StopSignal`]'s, a stream's retry pause, patience and
//! read-ahead rate, a closed clip's linger) takes a [`Timing`]: real time in the product, or a
//! clock a test steps. On a stepped clock nothing sleeps for a time at all: a thread waits for its
//! event alone, every step of the clock is one ([`Timing::on_step`]), and the thread then looks at
//! the clock.
//!
//! A stop does not reach a thread blocked in a socket; [`crate::Target::hang_up`] closes the
//! target's connections for that. Whoever has to act at the stop itself, on whichever thread it
//! comes, leaves the act with the signal ([`StopSignal::on_stop`]).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_model::time::{Clock, TimeSpan, Timestamp};

/// Whose time a wait follows (module doc).
#[derive(Clone)]
pub enum Timing {
    /// Clock seconds per real second; 1 in the product.
    Speed(u32),
    /// A clock a test steps.
    Stepped(Arc<dyn Stepped>),
}

/// A clock that moves only in steps and tells each.
pub trait Stepped: Clock {
    /// Calls `wake` after every step from now on, until it answers `false`: what it wakes is gone.
    fn on_step(&self, wake: Box<dyn Fn() -> bool + Send + Sync>);
}

impl Timing {
    /// The product's: the clock is real time.
    pub const fn real() -> Self {
        Self::Speed(1)
    }

    /// How long a thread sleeps for `span` of the clock; `None` on a stepped clock, whose every
    /// step wakes it ([`Timing::on_step`]).
    pub fn real_wait(&self, span: TimeSpan) -> Option<Duration> {
        match self {
            Self::Speed(speed) => {
                let hns = u64::try_from(span.as_hns()).unwrap_or(0);
                Some(Duration::from_nanos(hns.saturating_mul(100) / u64::from((*speed).max(1))))
            }
            Self::Stepped(_) => None,
        }
    }

    /// Runs `wake` on `owner` after every step of a stepped clock while `owner` lives. It takes the
    /// lock the owner's threads wait with and notifies them, so a thread between its look at the
    /// clock and its sleep misses no step.
    pub fn on_step<T: Send + Sync + 'static>(
        &self,
        owner: &Arc<T>,
        wake: impl Fn(&T) + Send + Sync + 'static,
    ) {
        if let Self::Stepped(clock) = self {
            let owner = Arc::downgrade(owner);
            clock.on_step(Box::new(move || owner.upgrade().map(|owner| wake(&owner)).is_some()));
        }
    }
}

/// The waits of a transfer (module doc).
pub trait Wait: Send + Sync {
    /// Waits until `span` after `from`, the moment the caller read off its clock, or less when the
    /// stop comes. `true` when the transfer must stop.
    fn wait(&self, from: Timestamp, span: TimeSpan) -> bool;
    /// Whether the transfer must stop, without waiting.
    fn stopped(&self) -> bool;
}

/// The stop of the transfers of one thread, set from another (module doc).
pub struct StopSignal {
    flag: Arc<Flag>,
    timing: Timing,
}

/// What a stop runs, once.
type Act = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Flag {
    stopped: Mutex<bool>,
    /// What the next stop runs ([`StopSignal::on_stop`]).
    acts: Mutex<Vec<Act>>,
    /// Notified under the lock by the stop, and by every step of a stepped clock.
    wake: Condvar,
}

impl Flag {
    // A poisoned lock means another thread panicked while it set the flag; the flag is a bool, so
    // its value is whole either way.
    fn stopped(&self) -> MutexGuard<'_, bool> {
        self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for StopSignal {
    fn default() -> Self {
        Self::new()
    }
}

impl StopSignal {
    /// A stop whose waits follow real time.
    pub fn new() -> Self {
        Self::on(Timing::real())
    }

    /// A stop whose waits follow `timing`.
    pub fn on(timing: Timing) -> Self {
        let flag = Arc::new(Flag::default());
        timing.on_step(&flag, |flag| {
            let _held = flag.stopped();
            flag.wake.notify_all();
        });
        Self { flag, timing }
    }

    /// Ends every wait and makes every later one return at once.
    pub fn stop(&self) {
        *self.flag.stopped() = true;
        self.flag.wake.notify_all();
        let acts = std::mem::take(&mut *self.acts());
        for act in acts {
            act();
        }
    }

    /// Runs `act` when the stop comes, on the thread that stops, or at once when it came already.
    /// An act that is never run goes with the signal.
    pub fn on_stop(&self, act: impl FnOnce() + Send + 'static) {
        let mut acts = self.acts();
        if !*self.flag.stopped() {
            acts.push(Box::new(act));
            return;
        }
        drop(acts);
        act();
    }

    fn acts(&self) -> MutexGuard<'_, Vec<Act>> {
        self.flag.acts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets transfers run again after a stop.
    pub fn reset(&self) {
        *self.flag.stopped() = false;
    }
}

impl Wait for StopSignal {
    fn wait(&self, from: Timestamp, span: TimeSpan) -> bool {
        let Flag { wake, .. } = &*self.flag;
        let stopped = self.flag.stopped();
        match &self.timing {
            Timing::Stepped(clock) => *wake
                .wait_while(stopped, |stopped| !*stopped && clock.now() < from + span)
                .unwrap_or_else(PoisonError::into_inner),
            timing @ Timing::Speed(_) => {
                let timeout = timing.real_wait(span).unwrap_or_default();
                let (stopped, _timed_out) = wake
                    .wait_timeout_while(stopped, timeout, |stopped| !*stopped)
                    .unwrap_or_else(PoisonError::into_inner);
                *stopped
            }
        }
    }

    fn stopped(&self) -> bool {
        *self.flag.stopped()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use clock_wait::ClockWait;
#[cfg(test)]
pub(crate) use step_clock::StepClock;

#[cfg(test)]
mod step_clock {
    use std::sync::{Arc, Mutex, PoisonError};

    use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};

    use super::{Stepped, Timing};

    type Wakes = Mutex<Vec<Box<dyn Fn() -> bool + Send + Sync>>>;

    /// A manual clock whose steps wake what waits on it ([`Timing::Stepped`]).
    #[derive(Clone)]
    pub(crate) struct StepClock {
        clock: ManualClock,
        wakes: Arc<Wakes>,
    }

    impl StepClock {
        pub(crate) fn new() -> Self {
            let wall = WallTime::from_unix_millis(1_794_500_000_000);
            Self { clock: ManualClock::new(Timestamp::from_hns(1), wall), wakes: Arc::default() }
        }

        pub(crate) fn timing(&self) -> Timing {
            Timing::Stepped(Arc::new(self.clone()))
        }

        /// Moves the clock by `span`, then wakes everything that waits on it.
        pub(crate) fn advance(&self, span: TimeSpan) {
            self.clock.advance(span);
            self.wakes.lock().unwrap_or_else(PoisonError::into_inner).retain(|wake| wake());
        }
    }

    impl Stepped for StepClock {
        fn on_step(&self, wake: Box<dyn Fn() -> bool + Send + Sync>) {
            self.wakes.lock().unwrap_or_else(PoisonError::into_inner).push(wake);
        }
    }

    impl Clock for StepClock {
        fn now(&self) -> Timestamp {
            self.clock.now()
        }

        fn wall_now(&self) -> WallTime {
            self.clock.wall_now()
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod clock_wait {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use bsp_model::time::{ManualClock, TimeSpan, Timestamp};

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
        fn wait(&self, _from: Timestamp, span: TimeSpan) -> bool {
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
    use super::*;

    #[test]
    fn a_wait_ends_with_its_time_on_the_clock_or_with_the_stop() {
        let clock = StepClock::new();
        let signal = StopSignal::on(clock.timing());
        let (start, hour) = (clock.now(), TimeSpan::from_secs(3600));
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| signal.wait(start, hour));
            clock.advance(TimeSpan::from_secs(1800));
            clock.advance(TimeSpan::from_secs(1800));
            assert!(!waiter.join().unwrap(), "time up, no stop");
            let waiter = scope.spawn(|| signal.wait(clock.now(), hour));
            signal.stop();
            assert!(waiter.join().unwrap(), "the hour-long wait ended with the stop");
        });
        assert!(signal.wait(clock.now(), hour) && signal.stopped());
        signal.reset();
        assert!(!signal.stopped());
    }

    #[test]
    fn what_was_left_with_the_signal_runs_once_at_the_stop_or_at_once_after_it() {
        let (tell, told) = std::sync::mpsc::channel();
        let act = |name: &'static str| {
            let tell = tell.clone();
            move || tell.send(name).unwrap()
        };
        let signal = StopSignal::new();
        signal.on_stop(act("before"));
        assert!(told.try_recv().is_err(), "no stop yet");
        signal.stop();
        signal.on_stop(act("after"));
        signal.stop();
        assert_eq!(told.try_iter().collect::<Vec<_>>(), ["before", "after"]);
    }

    #[test]
    fn a_wait_in_real_time_follows_the_clocks_speed_and_ends_with_the_stop() {
        assert_eq!(
            Timing::Speed(20).real_wait(TimeSpan::from_secs(10)),
            Some(Duration::from_millis(500))
        );
        let signal = StopSignal::new();
        assert!(!signal.wait(Timestamp::from_hns(1), TimeSpan::ZERO), "time up, no stop");
        std::thread::scope(|scope| {
            let waiter =
                scope.spawn(|| signal.wait(Timestamp::from_hns(1), TimeSpan::from_hns(i64::MAX)));
            signal.stop();
            assert!(waiter.join().unwrap(), "the endless wait ended with the stop");
        });
    }
}
