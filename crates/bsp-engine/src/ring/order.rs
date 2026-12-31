//! Boundaries in the order of submission: what a cut, a recording's start and end and a new
//! format wait for on the way from an encoder into the ring and a recording's feed.
//!
//! - **Why.** An encoder hands a packet out later than it took the frame: a video frame's when the
//!   next one comes, a sound chunk's two chunks (43 ms) later. "The encoder has nothing now" is
//!   therefore not "everything is out": a frame can be neither done nor failed yet. A cut on that
//!   answer lost the clip's last frame, a stop the recording's, and a start could take a keyframe
//!   that was submitted before it.
//! - **How.** The route counts what the encoder took ([`Order::submitted`]) and what came out
//!   ([`Order::settled`]) or failed for good ([`Order::lose`]). A [step](Order::then) stands behind
//!   everything submitted before it and runs once all of that is settled, the steps among
//!   themselves in the order they came. So a feed stays attached until its last packet, and the
//!   keyframe that starts a recording or a generation is one submitted after the start or the
//!   change.
//! - **Which.** A step learns how many of the submissions it waited for were lost. A cut tells the
//!   control thread, which goes on meanwhile ([`Answer`], `crate::control`'s `cuts`), and an end
//!   tells the recording ([`Loss`]).
//! - Counting allocates nothing, and neither does a step while no more than [`STEPS`] wait.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bsp_i18n::t;

/// The answers a cut can get: the video's and one of each sound track.
const ANSWERS: usize = 4;
/// Steps that may wait at one encoder before its queue grows: a recording's end and the next one's
/// start, a new format and a few cuts.
const STEPS: usize = 16;

/// The submissions of one encoder and the steps that wait behind them (module doc).
pub(crate) struct Order<S> {
    submitted: u64,
    settled: u64,
    steps: VecDeque<Waiting<S>>,
}

struct Waiting<S> {
    step: S,
    /// Runs once so many submissions are settled.
    after: u64,
    /// Those of them that give no packet, or none in time.
    lost: u64,
}

impl<S> Order<S> {
    pub(crate) fn new() -> Self {
        Self { submitted: 0, settled: 0, steps: VecDeque::with_capacity(STEPS) }
    }

    /// The encoder took a frame or a chunk.
    pub(crate) const fn submitted(&mut self) {
        self.submitted += 1;
    }

    /// The packet of the oldest submission is routed.
    pub(crate) const fn settled(&mut self) {
        self.settled += 1;
    }

    /// The encoder refused the newest submission after all.
    pub(crate) const fn refused(&mut self) {
        self.submitted -= 1;
    }

    /// The encoder is gone with everything it held.
    pub(crate) fn lose(&mut self) {
        self.give_up();
        self.settled = self.submitted;
    }

    /// Runs `step` once everything submitted so far is settled.
    pub(crate) fn then(&mut self, step: S) {
        self.push(step, self.submitted);
    }

    /// Runs `step` right behind the steps that already wait.
    pub(crate) fn behind(&mut self, step: S) {
        self.push(step, 0);
    }

    fn push(&mut self, step: S, after: u64) {
        self.steps.push_back(Waiting { step, after, lost: 0 });
    }

    /// Ends the wait of every step: what is still out counts as lost for it, and may still come.
    pub(crate) fn give_up(&mut self) {
        for waiting in &mut self.steps {
            waiting.lost = waiting.after.saturating_sub(self.settled);
            waiting.after = 0;
        }
    }

    /// The next step whose boundary is through, and how many of its submissions were lost.
    pub(crate) fn due(&mut self) -> Option<(S, u64)> {
        let settled = self.settled;
        let waiting = self.steps.pop_front_if(|waiting| waiting.after <= settled)?;
        Some((waiting.step, waiting.lost))
    }

    /// A step waits.
    pub(crate) fn waits(&self) -> bool {
        !self.steps.is_empty()
    }
}

/// Why something of before a cut or a recording's end is not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Loss {
    /// So many frames or chunks of sound failed in their encoder.
    Failed(u64),
    /// The track brought no sound any more, and its encoder keeps so many chunks until it does.
    Silent(u64),
    /// The thread is gone with what it held.
    Gone,
    /// A thread did not answer in time (`crate::control`'s `cuts`).
    Late,
}

impl Loss {
    /// The reason the user reads.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Failed(_) => t!("lost.failed"),
            Self::Silent(_) => t!("lost.silent"),
            Self::Gone => t!("lost.gone"),
            Self::Late => t!("lost.late"),
        }
    }
}

/// Called with each answer to a cut, on the thread that gives it: it must not wait.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// What the streams of one cut said so far. They write it here and then wake whoever asked, so no
/// answer is lost to a full queue.
pub(crate) struct Answers {
    said: Mutex<Said>,
    wake: Wake,
}

struct Said {
    /// The answers that are still to come.
    open: usize,
    /// It has room for every stream's.
    losses: Vec<Loss>,
}

/// One stream's answer to a cut, a clone for each stream more. One that is dropped says that its
/// stream is gone.
pub(crate) struct Answer {
    answers: Arc<Answers>,
    is_given: bool,
}

/// The first answer of a cut, and where they all are read.
pub(crate) fn answers(wake: Wake) -> (Answer, Arc<Answers>) {
    let said = Said { open: 1, losses: Vec::with_capacity(ANSWERS) };
    let answers = Arc::new(Answers { said: Mutex::new(said), wake });
    (Answer { answers: Arc::clone(&answers), is_given: false }, answers)
}

impl Answer {
    /// The stream's boundary is through, without what was lost.
    pub(crate) fn through(mut self, loss: Option<Loss>) {
        self.give(loss);
    }

    fn give(&mut self, loss: Option<Loss>) {
        self.is_given = true;
        {
            let mut said = self.answers.lock();
            said.open -= 1;
            said.losses.extend(loss);
        }
        (self.answers.wake)();
    }
}

impl Clone for Answer {
    fn clone(&self) -> Self {
        self.answers.lock().open += 1;
        Self { answers: Arc::clone(&self.answers), is_given: false }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if !self.is_given {
            self.give(Some(Loss::Gone));
        }
    }
}

impl Answers {
    fn lock(&self) -> MutexGuard<'_, Said> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether every stream answered.
    pub(crate) fn are_all_in(&self) -> bool {
        self.lock().open == 0
    }

    /// What the streams lost as far as they said it; [`Loss::Late`] for those that did not yet.
    pub(crate) fn losses(&self) -> Vec<Loss> {
        let said = self.lock();
        let late = (said.open > 0).then_some(Loss::Late);
        said.losses.iter().copied().chain(late).collect()
    }
}

/// A test's wait for the answers to a cut.
#[cfg(test)]
pub(crate) struct Waited(Arc<Answers>, std::sync::mpsc::Receiver<()>);

/// [`answers`] with a wait for them.
#[cfg(test)]
pub(crate) fn awaited() -> (Answer, Waited) {
    let (sender, woken) = std::sync::mpsc::channel();
    let wake = move || {
        // The test may have stopped waiting.
        let _gone = sender.send(());
    };
    let (answer, answers) = answers(Arc::new(wake));
    (answer, Waited(answers, woken))
}

#[cfg(test)]
impl Waited {
    /// What was lost, once every stream answered.
    pub(crate) fn wait(self) -> Vec<Loss> {
        while !self.0.are_all_in() {
            self.1.recv().expect("an answer that is given or dropped");
        }
        self.0.losses()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due(order: &mut Order<&'static str>) -> Vec<(&'static str, u64)> {
        std::iter::from_fn(|| order.due()).collect()
    }

    #[test]
    fn a_step_runs_once_everything_before_it_is_settled_and_nothing_after_it_holds_it_up() {
        let mut order = Order::new();
        order.then("empty");
        assert_eq!(due(&mut order), [("empty", 0)], "nothing is out");
        order.submitted();
        order.submitted();
        order.then("stop");
        order.behind("start");
        order.submitted();
        order.then("cut");
        order.settled();
        assert_eq!(due(&mut order), [], "one of the two is still out");
        order.settled();
        assert_eq!(due(&mut order), [("stop", 0), ("start", 0)]);
        assert!(order.waits());
        order.settled();
        assert_eq!(due(&mut order), [("cut", 0)]);
        assert!(!order.waits());
    }

    #[test]
    fn a_step_learns_the_losses_among_its_own_submissions_only() {
        let mut order = Order::new();
        order.submitted();
        order.lose();
        order.submitted();
        order.submitted();
        order.then("cut");
        order.submitted();
        order.settled();
        order.lose();
        assert_eq!(due(&mut order), [("cut", 1)], "not the one after it");
        order.submitted();
        order.submitted();
        order.refused();
        order.then("stop");
        order.give_up();
        assert_eq!(due(&mut order), [("stop", 1)], "what it waited for in vain");
        order.then("later");
        assert_eq!(due(&mut order), [], "the packet can still come");
        order.settled();
        assert_eq!(due(&mut order), [("later", 0)]);
    }

    #[test]
    fn a_cut_waits_for_every_stream_and_hears_what_each_lost() {
        let (answer, all) = awaited();
        let (sound, video) = (answer.clone(), answer);
        assert_eq!(all.0.losses(), [Loss::Late], "nobody said anything yet");
        let thread = std::thread::spawn(move || all.wait());
        sound.through(Some(Loss::Failed(2)));
        video.through(None);
        assert_eq!(thread.join().unwrap(), [Loss::Failed(2)]);
        let (answer, all) = awaited();
        answer.through(None);
        assert_eq!(all.wait(), []);
    }

    /// Regression: a command dropped with its answer was taken for one that was carried out.
    #[test]
    fn an_answer_that_is_dropped_says_that_its_stream_is_gone() {
        let (answer, all) = awaited();
        drop(answer.clone());
        answer.through(None);
        assert_eq!(all.wait(), [Loss::Gone]);
    }
}
