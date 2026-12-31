//! New screen rules for a detector at work (`super`): the package of its game changed while the
//! game runs, or came just now.
//!
//! - **Between two moments.** The control thread makes the detector with the new rules
//!   ([`super::setup`]) and hands it over ([`Renewer::send`]). The video thread looks once a second,
//!   with its statistics, and lets it take the old one's place once that is at rest
//!   (`bsp_detect::Detector::is_at_rest`): it has told every moment it saw and remembers none, so no
//!   moment is told twice. The new one reads the next pass, 100 ms later at the most, and a sign of a
//!   moment stands far longer on the screen, so none is missed. The match, the recording and the
//!   replay buffer go on.
//! - **After [`LONGEST`] at the latest.** A profile that reads something all the time never rests, and
//!   new rules may be what mends it. What the old one still holds goes out first; a banner that
//!   stands at that moment may be told once more.
//! - **At once** where nothing is read: no detector ran, the user has it switched off, or it
//!   stopped.
//! - **The video thread neither waits nor allocates, and frees nothing.** Both ways are channels it
//!   only tries, and the old detector goes back to the control thread, which drops it
//!   ([`Renewer::tidy`]).
//! - **Bounds.** One detector at work, one that waits, whose place a newer one takes, and one on its
//!   way in each direction: 20 KB of profile and masks and the pass's buffers each.

use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

use bsp_gpu::ToneState;
use bsp_model::time::{TimeSpan, Timestamp};

use super::{LiveDetector, RegionPass};
use crate::frame::encode::seam;
use crate::frame::outbox::Outbox;

/// How long new rules wait for the old ones' rest (our own; module doc).
pub(crate) const LONGEST: TimeSpan = TimeSpan::from_secs(60);

type Boxed<P> = Box<LiveDetector<P>>;

/// The control thread's end: hands over detectors with new rules.
pub(crate) struct Renewer<P: RegionPass> {
    to: Outbox<Boxed<P>>,
    done: Receiver<Boxed<P>>,
}

impl<P: RegionPass> Renewer<P> {
    /// Lets `detector` take the place of the one at work (module doc).
    pub(crate) fn send(&self, detector: LiveDetector<P>) {
        // A thread that is gone reads nothing more; the next stages begin with the rules of then.
        let _gone = self.to.send(Box::new(detector));
    }

    /// On the control thread's wakes: hands on what found no place, and drops the detectors whose
    /// place was taken.
    pub(crate) fn tidy(&self) {
        let _gone = self.to.flush();
        for detector in self.done.try_iter() {
            tracing::info!("new rules read the screen of {}", detector.profile.game().as_str());
        }
    }
}

/// The video thread's end: the detector at work and the one that waits for its place.
pub(crate) struct Detecting<P: RegionPass> {
    at_work: Option<Boxed<P>>,
    next: Option<Boxed<P>>,
    /// Since when one waits.
    since: Timestamp,
    news: Receiver<Boxed<P>>,
    done: SyncSender<Boxed<P>>,
    /// One that found no place on its way back.
    left: Option<Boxed<P>>,
}

/// Both ends, with the detector the stages begin with, if any.
pub(crate) fn renewed<P: RegionPass>(first: Option<LiveDetector<P>>) -> (Renewer<P>, Detecting<P>) {
    let ((to, news), (back, done)) = (mpsc::sync_channel(1), mpsc::sync_channel(1));
    let detecting = Detecting {
        at_work: first.map(Box::new),
        next: None,
        since: Timestamp::default(),
        news,
        done: back,
        left: None,
    };
    (Renewer { to: Outbox::new(to), done }, detecting)
}

impl<P: RegionPass> Detecting<P> {
    /// Sets the HDR tone map's state of the region pass (`crate::frame::tone`).
    pub(crate) fn set_tone(&mut self, state: ToneState) {
        if let Some(detector) = self.at_work.as_mut() {
            detector.set_tone(state);
        }
    }

    /// The frame at `time` ([`LiveDetector::on_frame`]).
    pub(crate) fn on_frame(&mut self, frame: &P::Frame, time: Timestamp) -> bool {
        self.at_work.as_mut().is_some_and(|detector| detector.on_frame(frame, time))
    }

    /// Once a second, at `now`: publishes the cost ([`LiveDetector::publish`]) and lets new rules
    /// take over (module doc).
    pub(crate) fn publish(&mut self, now: Timestamp) {
        if let Some(detector) = self.at_work.as_mut() {
            detector.publish();
        }
        if let Some(old) = self.left.take() {
            self.let_go(old);
        }
        if self.left.is_none()
            && let Ok(newer) = self.news.try_recv()
        {
            match self.next.replace(newer) {
                Some(unused) => self.let_go(unused),
                None => self.since = now,
            }
        }
        let is_late = now.since(self.since) >= LONGEST;
        let is_free = self.at_work.as_ref().is_none_or(|old| is_late || old.is_at_rest(now));
        if self.left.is_none()
            && is_free
            && let Some(mut next) = self.next.take()
        {
            if let Some(mut old) = self.at_work.take() {
                old.hand_over(&mut next);
                self.let_go(old);
            }
            self.at_work = Some(next);
            seam::rules_taken_over();
        }
    }

    /// Sends `detector` back to be dropped (module doc).
    fn let_go(&mut self, detector: Boxed<P>) {
        if let Err(TrySendError::Full(detector)) = self.done.try_send(detector) {
            self.left = Some(detector);
        }
    }
}

#[cfg(test)]
#[path = "renew_tests.rs"]
mod tests;
