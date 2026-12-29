//! How a storage's threads wait for its clock (RS-ENG-01, RS-TEST-06).
//!
//! The control thread of every storage sleeps in its mailbox until a message comes or the
//! plan's next change is due on the clock; its work threads wait in a transfer's or a stream's
//! pause ([`Pacing::timing`]). [`Pacing`] says how a wait on the clock becomes a wait of the
//! thread:
//!
//! - [`Pacing::Speed`]: the clock runs that many times as fast as real time; 1 in the product.
//! - [`Pacing::Stepped`]: a clock that moves only when the test says so ([`Steps`]). The thread
//!   waits for a message alone, and every step of the clock wakes it with one, as it wakes the
//!   work threads (`bsp_cloud::wait`, Whose time a wait follows), so the minute
//!   after a game or a back-off passes in the moment the test steps over it, whatever the
//!   machine's load.
//!
//! # The round barrier
//! A test that says "nothing happened" needs to know that the storage has taken in everything
//! it was told and then had nothing left to do. With [`Steps`] the mailbox says when it is
//! about to sleep with nothing left in it, and how many of the recorder's reports and of the
//! clock's steps it handed out so far ([`Steps::resting`]); [`Steps::wait_rest`] blocks the
//! test until the storage rests having handled the reports the test sent and every step. A rest
//! the mailbox declares while a step's message is on its way does not count, so a test never
//! reads the rest before a step as the rest after it. One mailbox waits on one [`Steps`]. Only
//! the clock and the storage's mail move its rounds, so a storage at rest does nothing more until
//! the next step or message. A control thread that ended rests for good ([`Steps::ended`]).

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_cloud::wait::{Stepped, Timing};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};

/// How a wait on the clock becomes a wait of the thread (module doc).
#[derive(Clone)]
pub enum Pacing {
    /// Clock seconds per real second.
    Speed(u32),
    /// The test's clock (module doc).
    Stepped(Arc<Steps>),
}

impl Pacing {
    /// The product's: the clock is real time.
    pub const fn real() -> Self {
        Self::Speed(1)
    }

    /// How long the thread sleeps for `span` of the clock without a message; `None` while
    /// the test steps the clock, whose every step is a message.
    pub fn real_wait(&self, span: TimeSpan) -> Option<Duration> {
        self.timing().real_wait(span)
    }

    /// The same for the waits of `bsp_cloud`.
    pub fn timing(&self) -> Timing {
        match self {
            Self::Speed(speed) => Timing::Speed(*speed),
            Self::Stepped(steps) => Timing::Stepped(Arc::clone(steps) as Arc<dyn Stepped>),
        }
    }

    /// The test's clock, while it steps one.
    pub fn steps(&self) -> Option<&Steps> {
        match self {
            Self::Stepped(steps) => Some(steps),
            Self::Speed(_) => None,
        }
    }
}

type Waker = Arc<dyn Fn() + Send + Sync>;
/// Wakes a work thread's wait; `false` once that thread is gone.
type StepWaker = Box<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
struct State {
    wakers: Vec<Waker>,
    /// The mailbox sleeps with nothing in it.
    resting: bool,
    /// The recorder's reports the mailbox handed out so far.
    reports: u64,
    /// The steps of the clock, and the step messages the mailbox handed out so far.
    steps: u64,
    ticks: u64,
    /// The control thread ended: it rests for good.
    ended: bool,
}

/// A clock the test steps, and the storage's rest (module doc).
pub struct Steps {
    hns: AtomicI64,
    wall_ms: AtomicI64,
    state: Mutex<State>,
    changed: Condvar,
    /// The waits of the work threads, apart from `state`: they are called under this lock.
    waits: Mutex<Vec<StepWaker>>,
}

impl Steps {
    /// A clock at `start` on the QPC timeline and at `wall` on the wall clock.
    pub fn new(start: Timestamp, wall: WallTime) -> Arc<Self> {
        Arc::new(Self {
            hns: AtomicI64::new(start.as_hns()),
            wall_ms: AtomicI64::new(wall.as_unix_millis()),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            waits: Mutex::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves the clock by `span` and wakes every mailbox and every work thread that waits on it.
    /// The storage counts as busy from here until it rests again, so a [`Steps::wait_rest`] after a
    /// step waits for the round the step caused.
    pub fn advance(&self, span: TimeSpan) {
        self.hns.fetch_add(span.as_hns(), Ordering::SeqCst);
        self.wall_ms.fetch_add(span.as_millis(), Ordering::SeqCst);
        let wakers = {
            let mut state = self.state();
            state.resting = false;
            state.steps += 1;
            state.wakers.clone()
        };
        // Outside the lock: a full mailbox holds the post until the thread, which may be on
        // its way to rest, has taken mail.
        for wake in &wakers {
            wake();
        }
        self.waits.lock().unwrap_or_else(PoisonError::into_inner).retain(|wake| wake());
    }

    /// Steps the clock `steps` times by `span`, waiting for the storage to rest after each with
    /// the `reports` the test sent (module doc).
    pub fn walk(&self, span: TimeSpan, steps: u32, reports: impl Fn() -> u64) {
        for _ in 0..steps {
            self.advance(span);
            self.wait_rest(reports());
        }
    }

    /// The storage's mailbox: `wake` posts a message that wakes its thread.
    pub fn on_advance(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.state().wakers.push(Arc::new(wake));
    }

    /// The storage's mailbox: it handed out `reports` of the recorder's reports and `ticks` of
    /// the clock's step messages so far and sleeps now with nothing in it.
    pub fn resting(&self, reports: u64, ticks: u64) {
        let mut state = self.state();
        state.resting = true;
        state.reports = reports;
        state.ticks = ticks;
        drop(state);
        self.changed.notify_all();
    }

    /// The storage's mailbox: a message woke it.
    pub fn woke(&self) {
        self.state().resting = false;
    }

    /// The storage's mailbox: its control thread ended, so it rests for good and every
    /// [`Steps::wait_rest`] returns.
    pub fn ended(&self) {
        self.state().ended = true;
        self.changed.notify_all();
    }

    /// Whether the storage's control thread ended.
    pub fn has_ended(&self) -> bool {
        self.state().ended
    }

    /// Blocks until the storage rests having handled at least `reports` of the recorder's
    /// reports and every step (module doc, The round barrier).
    pub fn wait_rest(&self, reports: u64) {
        let mut state = self.state();
        while !(state.ended
            || state.resting && state.reports >= reports && state.ticks >= state.steps)
        {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Clock for Steps {
    fn now(&self) -> Timestamp {
        Timestamp::from_hns(self.hns.load(Ordering::SeqCst))
    }

    fn wall_now(&self) -> WallTime {
        WallTime::from_unix_millis(self.wall_ms.load(Ordering::SeqCst))
    }
}

impl Stepped for Steps {
    fn on_step(&self, wake: StepWaker) {
        self.waits.lock().unwrap_or_else(PoisonError::into_inner).push(wake);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_pacing_waits_a_share_of_the_time() {
        let fast = Pacing::Speed(20).real_wait(TimeSpan::from_secs(10));
        assert_eq!(fast, Some(Duration::from_millis(500)));
    }
}
