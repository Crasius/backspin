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
//! the next step or message. In the product it wakes by itself as well, so the mailbox says too
//! how long it would sleep ([`Steps::sleeps`]): a step wakes it even where that is for ever. A
//! control thread that ended rests for good ([`Steps::ended`]).
//!
//! What is on its way to the storage counts as well, from the moment it is sent: mail for the
//! mailbox ([`Steps::posted`]) and a word for the storage's keeper ([`Steps::told`]). So a setting
//! that changed is in force before the next second passes, whatever the machine's load. The
//! resolver's answer counts from the moment it is asked: the quiet line is watched from its address
//! on, and a clock that ran ahead of it left a test waiting for an upload that no second starts.
//!
//! # Answers of the storage's own threads
//! Some of a storage's work runs in real time on threads it starts (a job that talks to a server),
//! and their answers arrive as mail the clock knows nothing of. A test that steps the clock while
//! such an answer is on its way can step past every round that needed it, as fast as the machine
//! steps. So the mailbox counts those answers too ([`Steps::answered`]), and
//! a test that needs one waits for the rest after it ([`Steps::wait_answers`]) instead of
//! stepping. What the storage posts to itself, a page's ask or the end of its own work, has a count
//! of its own ([`Steps::took_own`], [`Steps::wait_own`]): what is planned from such an end on is
//! planned from a later moment when the test stepped the clock before it.
//!
//! # A test that stands for ever
//! Whoever waits for something that happens only at a later moment waits for good, because nobody
//! steps the clock any more: every thread sleeps, and none of them says why. So the storage and the
//! host say what they sleep for ([`Steps::due`]), and the last such line in the log of a test the
//! runner ended names the moment it never reached.

use std::collections::BTreeMap;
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
    /// The answers of the storage's own threads the mailbox handed out so far (module doc).
    answers: u64,
    /// The mail that was sent, and what the mailbox handed out of it.
    posted: u64,
    taken: u64,
    /// The words for the storage's keeper, and those it worked off. They outlive a control thread.
    told: u64,
    heard: u64,
    /// How long the mailbox would sleep now without a message.
    sleep: Option<TimeSpan>,
    /// The mail of the storage to itself it took in so far.
    own: u64,
    /// The control thread ended: it rests for good.
    ended: bool,
    /// What each sleeper waits for on the clock, and when that is.
    due: BTreeMap<&'static str, Vec<Due>>,
    /// What was said of it last ([`standing`]).
    standing: String,
}

/// Something that happens at a moment of the clock.
pub type Due = (Timestamp, String);

impl State {
    /// The storage has worked off everything that was sent to it, and `wanted` holds of the rest.
    fn is_at_rest(&self, wanted: impl Fn(&Self) -> bool) -> bool {
        let is_idle = || {
            self.resting && self.taken >= self.posted && self.ticks >= self.steps && wanted(self)
        };
        self.heard >= self.told && (self.ended || is_idle())
    }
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

    /// The storage's mailbox begins: `wake` posts a message that wakes its thread. What was stepped
    /// before is nothing it has to work off.
    pub fn on_advance(&self, wake: impl Fn() + Send + Sync + 'static) {
        let mut state = self.state();
        let (told, heard) = (state.told, state.heard);
        *state = State { wakers: vec![Arc::new(wake)], told, heard, ..State::default() };
    }

    /// The storage's mailbox: it handed out `reports` of the recorder's reports and `ticks` of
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
        let next = sleep.map(|sleep| (self.now() + sleep, "its next look".to_owned()));
        self.due("the storage", next.into_iter().collect());
    }

    /// `who` sleeps now until something comes or one of `all` is due (module doc, A test that stands
    /// for ever).
    pub fn due(&self, who: &'static str, all: Vec<Due>) {
        let mut state = self.state();
        state.due.insert(who, all);
        let says = standing(self.now(), &state.due);
        if state.standing != says {
            tracing::info!("{says}");
            state.standing = says;
        }
    }

    /// How long the storage that rests would sleep in the product; `None` until a message comes.
    pub fn sleeps(&self) -> Option<TimeSpan> {
        self.state().sleep
    }

    /// Mail is on its way to the mailbox.
    pub fn posted(&self) {
        self.state().posted += 1;
    }

    /// The storage's mailbox: it handed that mail out, or it is gone and nobody will.
    pub fn taken(&self) {
        self.state().taken += 1;
        self.changed.notify_all();
    }

    /// A word is on its way to the storage's keeper.
    pub fn told(&self) {
        self.state().told += 1;
    }

    /// The storage's keeper: it worked a word off, and what follows of it is posted.
    pub fn heard(&self) {
        self.state().heard += 1;
        self.changed.notify_all();
    }

    /// The storage's mailbox: a message woke it.
    pub fn woke(&self) {
        self.state().resting = false;
    }

    /// The storage's mailbox: it handed out an answer of one of the storage's own threads
    /// (module doc, Answers of the storage's own threads).
    pub fn answered(&self) {
        let mut state = self.state();
        state.answers += 1;
        state.resting = false;
    }

    /// The storage's mailbox: it handed out mail the storage posted to itself (module doc, Answers of
    /// the storage's own threads).
    pub fn took_own(&self) {
        let mut state = self.state();
        state.own += 1;
        state.resting = false;
    }

    /// The storage's mailbox: its control thread ended, so it rests for good and every
    /// [`Steps::wait_rest`] returns.
    pub fn ended(&self) {
        self.state().ended = true;
        self.changed.notify_all();
    }

    /// The answers of the storage's own threads it took in so far.
    pub fn answers(&self) -> u64 {
        self.state().answers
    }

    /// The mail of the storage to itself it took in so far.
    pub fn own(&self) -> u64 {
        self.state().own
    }

    /// Whether a [`Steps::wait_rest`] would return at once.
    #[cfg(test)]
    pub(crate) fn rests(&self) -> bool {
        self.state().is_at_rest(|_| true)
    }

    /// Whether the storage's control thread ended.
    pub fn has_ended(&self) -> bool {
        self.state().ended
    }

    /// Blocks until the storage rests having handled at least `reports` of the recorder's
    /// reports and every step (module doc, The round barrier).
    pub fn wait_rest(&self, reports: u64) {
        let mut state = self.state();
        while !state.is_at_rest(|state| state.reports >= reports) {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Blocks until the storage rests and would sleep in the product for a time `wanted` holds of.
    pub fn wait_sleep(&self, wanted: impl Fn(Option<TimeSpan>) -> bool) {
        let mut state = self.state();
        while !state.is_at_rest(|state| wanted(state.sleep)) {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Blocks until the storage rests having taken in at least `answers` answers of its own
    /// threads and every step (module doc, Answers of the storage's own threads).
    pub fn wait_answers(&self, answers: u64) {
        let mut state = self.state();
        while !state.is_at_rest(|state| state.answers >= answers) {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Blocks until the storage rests having taken in at least `own` mail to itself and every step
    /// (module doc, Answers of the storage's own threads).
    pub fn wait_own(&self, own: u64) {
        let mut state = self.state();
        while !state.is_at_rest(|state| state.own >= own) {
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// What is due while the clock stands at `now`.
fn standing(now: Timestamp, due: &BTreeMap<&'static str, Vec<Due>>) -> String {
    let all = due.iter().flat_map(|(who, all)| all.iter().map(move |(at, what)| (at, who, what)));
    let mut all: Vec<_> = all.collect();
    all.sort();
    let each = all.iter().map(|(at, who, what)| {
        format!(" In {} ms: {who}, {what}.", at.since(now).as_millis().max(0))
    });
    format!("The clock stands.{}", each.collect::<String>())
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

    #[test]
    fn a_clock_that_stands_says_what_is_due_on_it_and_when() {
        let steps = Steps::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let says = || steps.state().standing.clone();
        let at = |seconds| steps.now() + TimeSpan::from_secs(seconds);
        steps
            .due("the host", vec![(at(5), "the read".to_owned()), (at(900), "a round".to_owned())]);
        steps.advance(TimeSpan::from_secs(1));
        steps.resting(0, 0, Some(TimeSpan::from_secs(29)));
        assert_eq!(
            says(),
            "The clock stands. In 4000 ms: the host, the read. \
             In 29000 ms: the storage, its next look. In 899000 ms: the host, a round."
        );
        steps.due("the host", Vec::new());
        steps.resting(0, 0, None);
        assert_eq!(says(), "The clock stands.");
    }
}
