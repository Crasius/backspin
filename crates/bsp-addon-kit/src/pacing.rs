//! How an add-on's control thread waits for its clock (RS-ENG-01, RS-TEST-06).
//!
//! The control thread of every add-on sleeps in its mailbox until a message comes or the
//! plan's next change is due on the clock. [`Pacing`] says how a wait on the clock becomes a
//! wait of the thread:
//!
//! - [`Pacing::Speed`]: the clock runs that many times as fast as real time; 1 in the product.
//!   The app's end-to-end check runs the shipped program faster (the add-on's test launch).
//! - [`Pacing::Stepped`]: a clock that moves only when the test says so ([`Steps`]). The thread
//!   waits for a message alone, and every step of the clock wakes it with one, so the minute
//!   after a game or a back-off passes in the moment the test steps over it, whatever the
//!   machine's load. A test that runs the add-on as a child process steps the child's clock
//!   over the child's standard input and error (`addon-cloud-s3`, `tests/shipped.rs`).
//!
//! # The round barrier
//! A test that says "nothing happened" needs to know that the add-on has taken in everything
//! it was told and then had nothing left to do. With [`Steps`] the mailbox says when it is
//! about to sleep with nothing left in it, and how many of the recorder's reports and of the
//! clock's steps it handed out so far ([`Steps::resting`]); [`Steps::wait_rest`] blocks the
//! test until the add-on rests having handled the reports the test sent and every step. A rest
//! the mailbox declares while a step's message is on its way does not count, so a test never
//! reads the rest before a step as the rest after it. One mailbox waits on one [`Steps`]. Only
//! the clock and the add-on's mail move its rounds, so an add-on at rest does nothing more until
//! the next step or message. In the product it wakes by itself as well, so the mailbox says too
//! how long it would sleep ([`Steps::sleeps`]): a step wakes it even where that is for ever. A
//! control thread that ended rests for good ([`Steps::ended`]).
//!
//! # Answers of the add-on's own threads
//! Some of an add-on's work runs in real time on threads it starts (a resolver, a job that talks
//! to a server), and their answers arrive as mail the clock knows nothing of. A test that steps
//! the clock while such an answer is on its way can step past every round that needed it, as
//! fast as the machine steps. So the mailbox counts those answers too ([`Steps::answered`]), and
//! a test that needs one waits for the rest after it ([`Steps::wait_answers`]) instead of
//! stepping.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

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
        match self {
            Self::Speed(speed) => {
                let hns = u64::try_from(span.as_hns()).unwrap_or(0);
                Some(Duration::from_nanos(hns.saturating_mul(100) / u64::from((*speed).max(1))))
            }
            Self::Stepped(_) => None,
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
    /// How long the mailbox would sleep now without a message.
    sleep: Option<TimeSpan>,
    /// The answers of the add-on's own threads the mailbox handed out so far (module doc).
    answers: u64,
    /// The control thread ended: it rests for good.
    ended: bool,
}

/// A clock the test steps, and the add-on's rest (module doc).
pub struct Steps {
    hns: AtomicI64,
    wall_ms: AtomicI64,
    state: Mutex<State>,
    changed: Condvar,
}

impl Steps {
    /// A clock at `start` on the QPC timeline and at `wall` on the wall clock.
    pub fn new(start: Timestamp, wall: WallTime) -> Arc<Self> {
        Arc::new(Self {
            hns: AtomicI64::new(start.as_hns()),
            wall_ms: AtomicI64::new(wall.as_unix_millis()),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves the clock by `span` and wakes every mailbox that waits on it. The add-on counts
    /// as busy from here until it rests again, so a [`Steps::wait_rest`] after a step waits
    /// for the round the step caused.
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
    }

    /// Steps the clock `steps` times by `span`, waiting for the add-on to rest after each with
    /// the `reports` the test sent (module doc).
    pub fn walk(&self, span: TimeSpan, steps: u32, reports: impl Fn() -> u64) {
        for _ in 0..steps {
            self.advance(span);
            self.wait_rest(reports());
        }
    }

    /// The add-on's mailbox: `wake` posts a message that wakes its thread.
    pub fn on_advance(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.state().wakers.push(Arc::new(wake));
    }

    /// The add-on's mailbox: it handed out `reports` of the recorder's reports and `ticks` of
    /// the clock's step messages so far and sleeps now with nothing in it, for `sleep` in the
    /// product.
    pub fn resting(&self, reports: u64, ticks: u64, sleep: Option<TimeSpan>) {
        let mut state = self.state();
        state.resting = true;
        state.reports = reports;
        state.ticks = ticks;
        state.sleep = sleep;
        drop(state);
        self.changed.notify_all();
    }

    /// How long the add-on that rests would sleep in the product; `None` until a message comes.
    pub fn sleeps(&self) -> Option<TimeSpan> {
        self.state().sleep
    }

    /// The add-on's mailbox: a message woke it.
    pub fn woke(&self) {
        self.state().resting = false;
    }

    /// The add-on's mailbox: it handed out an answer of one of the add-on's own threads
    /// (module doc, Answers of the add-on's own threads).
    pub fn answered(&self) {
        let mut state = self.state();
        state.answers += 1;
        state.resting = false;
    }

    /// The add-on's mailbox: its control thread ended, so it rests for good and every
    /// [`Steps::wait_rest`] returns.
    pub fn ended(&self) {
        self.state().ended = true;
        self.changed.notify_all();
    }

    /// Whether the add-on's control thread ended.
    pub fn has_ended(&self) -> bool {
        self.state().ended
    }

    /// Blocks until the add-on rests having handled at least `reports` of the recorder's
    /// reports and every step (module doc, The round barrier). The test's watchdog is the hang
    /// guard.
    pub fn wait_rest(&self, reports: u64) {
        let mut state = self.state();
        while !(state.ended
            || state.resting && state.reports >= reports && state.ticks >= state.steps)
        {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Blocks until the add-on rests having taken in at least `answers` answers of its own
    /// threads and every step (module doc, Answers of the add-on's own threads). The test's
    /// watchdog is the hang guard.
    pub fn wait_answers(&self, answers: u64) {
        let mut state = self.state();
        while !(state.ended
            || state.resting && state.answers >= answers && state.ticks >= state.steps)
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU32;

    use super::*;

    #[test]
    fn a_step_moves_both_clocks_wakes_the_mailbox_and_waits_for_its_rest() {
        let _watchdog = bsp_testkit::Watchdog::new("steps", Duration::from_secs(20));
        let steps = Steps::new(Timestamp::from_hns(10), WallTime::from_unix_millis(1000));
        let woken = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&woken);
        steps.on_advance(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        steps.resting(2, 0, None);
        steps.wait_rest(2);
        steps.advance(TimeSpan::from_secs(1));
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        assert_eq!(steps.now(), Timestamp::from_hns(10) + TimeSpan::from_secs(1));
        assert_eq!(steps.wall_now(), WallTime::from_unix_millis(2000));
        // The step made it busy, and a rest declared before its message was taken does not
        // count: the test's wait ends with the rest that follows the step.
        steps.resting(3, 0, None);
        let mailbox = {
            let steps = Arc::clone(&steps);
            std::thread::spawn(move || steps.resting(3, 1, None))
        };
        steps.wait_rest(3);
        mailbox.join().unwrap();
        assert_eq!(Pacing::Stepped(steps).real_wait(TimeSpan::from_secs(9)), None);
        let fast = Pacing::Speed(20).real_wait(TimeSpan::from_secs(10));
        assert_eq!(fast, Some(Duration::from_millis(500)));
    }

    /// A rest before an answer came does not end the wait for it; the rest after it does.
    #[test]
    fn a_wait_for_an_answer_ends_with_the_rest_after_it() {
        let _watchdog = bsp_testkit::Watchdog::new("answers", Duration::from_secs(20));
        let steps = Steps::new(Timestamp::from_hns(10), WallTime::from_unix_millis(1000));
        steps.resting(0, 0, None);
        let (done, waited) = std::sync::mpsc::channel();
        let test = {
            let steps = Arc::clone(&steps);
            std::thread::spawn(move || {
                steps.wait_answers(1);
                done.send(()).unwrap();
            })
        };
        // The mailbox takes the answer: it is busy until it rests again.
        steps.answered();
        assert!(waited.try_recv().is_err(), "no rest after the answer yet");
        steps.resting(0, 0, None);
        waited.recv_timeout(Duration::from_secs(10)).expect("the rest after the answer");
        test.join().unwrap();
    }
}
