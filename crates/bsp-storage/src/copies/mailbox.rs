//! The control thread's mailbox: everything that wakes it (`super`, Threads).
//!
//! One bounded channel of `CAPACITY` messages. A sender waits when it is full and nothing is
//! dropped: a recorder's report of a game must arrive, and in its order. A sender that waits
//! holds up only itself: the pipe threads stop reading from the app or the recorder, whose own
//! outboxes are bounded and count what they drop (`bsp_ipc`); the storage's own threads have
//! nothing else to do. The control thread drains the mailbox before each round.
//!
//! How long it sleeps without mail is the clock's [`Pacing`]: real time in the product, a
//! clock the test steps in the process tests, whose every step is a `Mail::Tick` and whose
//! round barrier the mailbox feeds when it is about to sleep with nothing in it
//! (`crate::pacing`).

use std::cell::Cell;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use bsp_ipc::ClientId;
use bsp_ipc::storage::message::ToStorage;
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_model::time::TimeSpan;

use super::sends::Sending;
use super::work::Outcome;
use crate::pacing::{Pacing, Steps};

/// Messages the mailbox holds before a sender waits (our own).
const CAPACITY: usize = 64;

/// What wakes the control thread; `M` is the storage's own (`super::Desk::Mail`).
pub(super) enum Mail<M> {
    /// The test stepped the clock (module doc); the round after it looks at the time.
    Tick,
    /// The app asked for something on the storage's pipe.
    Command { client: ClientId, command: ToStorage },
    /// The app `client` left the storage's pipe.
    Gone { client: ClientId },
    /// The recorder reported its state.
    Recorder(RecorderState),
    /// The pipe to the recorder closed.
    RecorderLost,
    /// The resolver's answer to the request `round` (`crate::uploads::line`).
    Resolved { round: u64, address: Option<IpAddr> },
    /// The worker's job `job` ended (`super::work`).
    Done { job: u64, outcome: Outcome },
    /// A job of the storage's own needs this clip at the place (`super::sends`).
    Send(Sending),
    /// That job was stopped, and so is the clip's copy.
    Unsend(ClipId),
    /// What the storage posted to itself: a page's ask, the end of its own work.
    Own(M),
    /// Whoever runs the storage ends it.
    Stop,
}

/// The sending side, one clone per thread that reports to the control thread.
pub struct Post<M> {
    mail: SyncSender<Mail<M>>,
    /// Counts what is on its way while a test steps the clock.
    steps: Option<Arc<Steps>>,
}

impl<M> Clone for Post<M> {
    fn clone(&self) -> Self {
        Self { mail: self.mail.clone(), steps: self.steps.clone() }
    }
}

impl<M: Send + 'static> Post<M> {
    /// Queues the storage's own `mail`, as `Self::send` does.
    pub fn own(&self, mail: M) {
        self.send(Mail::Own(mail));
    }

    /// Ends the control thread, after everything that was posted before.
    pub fn stop(&self) {
        self.send(Mail::Stop);
    }

    /// Queues `mail`, waiting while the mailbox is full. Mail for a control thread that has
    /// ended goes nowhere: the process is on its way out.
    pub(super) fn send(&self, mail: Mail<M>) {
        self.promise().keep(mail);
    }

    /// Mail that will come: it is on its way from now on, so a test's clock stands until it is
    /// there or nobody can send it any more.
    pub(super) fn promise(&self) -> Promised<M> {
        if let Some(steps) = &self.steps {
            steps.posted();
        }
        Promised(Some(self.clone()))
    }

    /// Queues what was counted as on its way before.
    fn hand_over(&self, mail: Mail<M>) {
        let sent = self.mail.send(mail);
        if let Some(steps) = self.steps.as_ref().filter(|_| sent.is_err()) {
            steps.taken();
        }
    }
}

/// One piece of mail somebody waits for ([`Post::promise`]).
pub(super) struct Promised<M: Send + 'static>(Option<Post<M>>);

impl<M: Send + 'static> Promised<M> {
    pub(super) fn keep(mut self, mail: Mail<M>) {
        if let Some(post) = self.0.take() {
            post.hand_over(mail);
        }
    }
}

impl<M: Send + 'static> Drop for Promised<M> {
    /// It does not come any more.
    fn drop(&mut self) {
        if let Some(steps) = self.0.take().and_then(|post| post.steps) {
            steps.taken();
        }
    }
}

/// The receiving side, owned by the control thread.
pub(super) struct Mailbox<M> {
    arrived: Receiver<Mail<M>>,
    pacing: Pacing,
    /// The recorder's reports and the clock's steps handed out so far, for the round barrier
    /// (module doc).
    reports: Cell<u64>,
    ticks: Cell<u64>,
}

impl<M: Send + 'static> Mailbox<M> {
    pub(super) fn new(pacing: Pacing) -> (Post<M>, Self) {
        let (mail, arrived) = sync_channel(CAPACITY);
        let steps = match &pacing {
            Pacing::Stepped(steps) => Some(Arc::clone(steps)),
            Pacing::Speed(_) => None,
        };
        let post = Post { mail, steps };
        if let Some(steps) = pacing.steps() {
            let ticks = post.clone();
            steps.on_advance(move || ticks.send(Mail::Tick));
        }
        (post, Self { arrived, pacing, reports: Cell::new(0), ticks: Cell::new(0) })
    }

    /// The next message; `None` when `wait` of the clock passed without one. Without a wait it
    /// sleeps until a message comes, however long that takes.
    pub(super) fn recv(&self, wait: Option<TimeSpan>) -> Option<Mail<M>> {
        if let Some(mail) = self.try_recv() {
            return Some(mail);
        }
        let steps = self.pacing.steps();
        if let Some(steps) = steps {
            steps.resting(self.reports.get(), self.ticks.get(), wait);
        }
        let mail = match wait.and_then(|wait| self.pacing.real_wait(wait)) {
            Some(real) => self.arrived.recv_timeout(real).ok(),
            None => self.arrived.recv().ok(),
        };
        if let Some(steps) = steps {
            steps.woke();
        }
        mail.map(|mail| self.counted(mail))
    }

    /// A message that is already there.
    pub(super) fn try_recv(&self) -> Option<Mail<M>> {
        self.arrived.try_recv().ok().map(|mail| self.counted(mail))
    }

    fn counted(&self, mail: Mail<M>) -> Mail<M> {
        if let Some(steps) = self.pacing.steps() {
            steps.taken();
        }
        match mail {
            Mail::Recorder(_) => self.reports.set(self.reports.get() + 1),
            Mail::Tick => self.ticks.set(self.ticks.get() + 1),
            // The answers of the threads the control thread started (`crate::pacing`, Answers of
            // the storage's own threads).
            Mail::Resolved { .. } | Mail::Done { .. } => {
                if let Some(steps) = self.pacing.steps() {
                    steps.answered();
                }
            }
            Mail::Own(_) => {
                if let Some(steps) = self.pacing.steps() {
                    steps.took_own();
                }
            }
            _ => {}
        }
        mail
    }
}

impl<M> Drop for Mailbox<M> {
    /// The control thread ended: a test that steps its clock waits for it no more.
    fn drop(&mut self) {
        if let Some(steps) = self.pacing.steps() {
            steps.ended();
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::time::{Timestamp, WallTime};

    use super::*;

    /// Regression: the clock of a test ran past the resolver's answer, and the upload it stepped
    /// towards never began.
    #[test]
    fn the_clock_stands_until_mail_that_was_promised_is_there() {
        let steps = Steps::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0));
        let (post, mailbox) = Mailbox::<()>::new(Pacing::Stepped(Arc::clone(&steps)));
        let rests = || {
            while mailbox.try_recv().is_some() {}
            steps.resting(0, 0, None);
            steps.rests()
        };
        assert!(rests());
        let (answer, none) = (post.promise(), post.promise());
        assert!(!rests());
        answer.keep(Mail::Resolved { round: 1, address: None });
        assert!(!rests(), "one is still to come");
        drop(none);
        assert!(rests(), "nobody can send it any more");
    }
}
