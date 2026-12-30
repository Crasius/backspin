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
//! - **Which.** A step learns how many of the submissions it waited for were lost, and a cut
//!   tells the control thread ([`Answer`], [`Answers::wait`]).
//! - Counting allocates nothing; a step takes one entry of the queue, which holds the few commands
//!   the control thread sends about a recording and a clip.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

/// The answers a cut can get: the video's and one of each sound track.
const ANSWERS: usize = 4;
/// The longest a cut waits for its answer, our own number. Every thread answers by itself much
/// earlier, also when its encoder failed (`frame::encode`, Boundaries; `crate::audio`,
/// Boundaries); past this one stands in a call of the driver that does not come back, and the
/// control thread goes on without it.
const ANSWER_WAIT: Duration = Duration::from_secs(10);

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
    pub(crate) const fn new() -> Self {
        Self { submitted: 0, settled: 0, steps: VecDeque::new() }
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

/// What became of everything handed in before a cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    /// It is in the ring.
    Whole,
    /// So many frames and sound packets failed for good; the rest is in the ring.
    Lost(u64),
    /// A thread did not answer in time ([`ANSWER_WAIT`]).
    Unanswered,
}

/// One stream's answer to a cut; dropped once its boundary is through.
#[derive(Clone, Debug)]
pub(crate) struct Answer(SyncSender<u64>);

/// Where the control thread waits for every [`Answer`] of a cut.
#[derive(Debug)]
pub(crate) struct Answers(Receiver<u64>);

/// A cut's answer, to be cloned for each stream that is asked, and the wait for them all.
pub(crate) fn answers() -> (Answer, Answers) {
    let (sender, receiver) = mpsc::sync_channel(ANSWERS);
    (Answer(sender), Answers(receiver))
}

impl Answer {
    /// The stream's boundary is through, `lost` of its submissions failed.
    pub(crate) fn through(self, lost: u64) {
        if lost > 0 {
            // There is room for every stream's one answer; a cut that gave up hears nothing.
            let _heard = self.0.try_send(lost);
        }
    }
}

impl Answers {
    /// Waits until every answer is given.
    pub(crate) fn wait(self) -> Settled {
        let mut lost = 0;
        loop {
            match self.0.recv_timeout(ANSWER_WAIT) {
                Ok(more) => lost += more,
                Err(RecvTimeoutError::Disconnected) if lost == 0 => return Settled::Whole,
                Err(RecvTimeoutError::Disconnected) => return Settled::Lost(lost),
                Err(RecvTimeoutError::Timeout) => return Settled::Unanswered,
            }
        }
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
    fn a_cut_waits_for_every_stream_and_adds_up_what_they_lost() {
        let (answer, all) = answers();
        let (sound, video) = (answer.clone(), answer);
        let thread = std::thread::spawn(move || all.wait());
        sound.through(2);
        video.through(1);
        assert_eq!(thread.join().unwrap(), Settled::Lost(3));
        let (answer, all) = answers();
        answer.through(0);
        assert_eq!(all.wait(), Settled::Whole);
    }
}
