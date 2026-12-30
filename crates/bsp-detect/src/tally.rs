//! The tally: words that stand side by side, each a badge of its own, become one event per badge
//! (rule `detect`, DT-05). A pure, synchronous state machine, tested with tick sequences.
//!
//! Some games answer each thing the player did with a badge of its own instead of one banner
//! that is replaced: Deadlock puts a `KILL` or an `ASSIST` badge at the top centre for every
//! hero the player killed or helped to kill, shows each for a fixed while, and lets the badges
//! of one fight stand side by side as a centred group, so every badge moves when one joins or
//! leaves. [`crate::fusion`] follows one banner by its word and
//! its place and cannot read that: two kills at once are two badges of one word, and a badge
//! that moves because its neighbour left is no new kill.
//!
//! So this machine does not follow a badge. It counts: on every tick the detector hands it one
//! item per badge it sees, of the badge's kind: every word the banner rule reads
//! ([`crate::banner::BannerRule::words`]), or, with a disc row ([`crate::disc`]), every
//! disc of a kind plus every word that lies in no disc. Per event kind
//! - **Fire.** A count above the badges known to be there, on `fire_ticks` ticks, is new
//!   badges: as many as the least count of those ticks is above the known ones. Each fires one
//!   event, stamped with the first of those ticks. The ticks need not follow each other: a rise
//!   survives up to `gap_ticks` ticks in a row without its count, since a word under site
//!   compression or over a busy scene reads on and off, and starts over after more. One view
//!   decides nothing: a word that reads as another for a tick, or a second word that shows for
//!   one, fires nothing.
//! - **A badge lives `life_ticks`.** A known badge is taken to be there from its first view for
//!   `life_ticks` ticks, whether the rule reads it or not, and is forgotten then. The game shows
//!   a badge for a fixed while, so a tick that loses the word (bright ground behind it, the
//!   badges moving as one joins) changes nothing, and a word read again after such ticks is
//!   the badge it was, not a new one. A word still counted once every known badge has outlived
//!   its life is the next badge: a badge that takes the place of one that just left fires when
//!   the first has outlived its life, late by at most the life's margin over the badge's stay.
//! - **One event at a time.** Badges that come together (two kills at once, a kill and an
//!   assist) fire their events `fire_ticks` ticks apart, each with the time its badge was first
//!   seen: [`crate::Detector`] holds an event back for a few ticks and holds one at a time.
//!
//! Where a badge stands does not matter, so the shifts within the group cost nothing. The
//! confidence is the best score of the firing ticks' items in percent (a word's correlation, a
//! disc's lit share of its rim), capped at `confidence_cap` like a banner's.
//!
//! Every buffer is allocated in [`Tally::new`]; a step allocates nothing.

use std::collections::VecDeque;

use bsp_model::event::{Event, EventKind, EventSource};
use bsp_model::time::Timestamp;

use crate::fusion::confidence_of;
use crate::profile::{Action, TallySpec};

/// The most badges of one kind known at once: our own bound, above every group seen.
const MAX_BADGES: usize = 8;
/// The most events that wait to be passed on: our own bound.
const MAX_WAITING: usize = 16;

/// The badges of one event kind.
#[derive(Clone, Copy, Debug)]
struct Kind {
    event: EventKind,
    /// The steps the known badges were first seen at, oldest first.
    born: [u32; MAX_BADGES],
    known: usize,
    /// The words of the kind on the current tick, and the best of their scores.
    seen: usize,
    score: f32,
    rise: Rise,
}

/// The ticks with more words of a kind than known badges, at most `gap_ticks` apart.
#[derive(Clone, Copy, Debug, Default)]
struct Rise {
    ticks: u16,
    /// The ticks in a row without such a count since the last one.
    quiet: u16,
    /// The least count of those ticks.
    least: usize,
    /// The first of those ticks: its time and its step.
    since: Timestamp,
    step: u32,
    /// The best score of those ticks.
    best: f32,
}

impl Kind {
    /// Forgets the badges that outlived `life` at the step `now`.
    fn expire(&mut self, now: u32, life: u16) {
        let outlived = |born: &u32| now.wrapping_sub(*born) > u32::from(life);
        let gone = self.born.iter().take(self.known).take_while(|born| outlived(born)).count();
        if gone > 0 {
            self.born.copy_within(gone..self.known, 0);
            self.known -= gone;
        }
    }

    /// One tick's count: the new badges it confirms, with the rise they came from.
    fn count(&mut self, time: Timestamp, now: u32, spec: TallySpec) -> Option<(usize, Rise)> {
        if self.seen <= self.known {
            self.rise.quiet = self.rise.quiet.saturating_add(1);
            if self.rise.quiet > spec.gap_ticks {
                self.rise.ticks = 0;
            }
            return None;
        }
        if self.rise.ticks == 0 {
            self.rise =
                Rise { ticks: 0, quiet: 0, least: self.seen, since: time, step: now, best: 0.0 };
        }
        let rise = &mut self.rise;
        rise.quiet = 0;
        rise.ticks += 1;
        rise.least = rise.least.min(self.seen);
        rise.best = rise.best.max(self.score);
        if rise.ticks < spec.fire_ticks {
            return None;
        }
        let rise = std::mem::take(&mut self.rise);
        let total = rise.least.min(MAX_BADGES);
        let new = total.saturating_sub(self.known);
        for born in self.born.iter_mut().take(total).skip(self.known) {
            *born = rise.step;
        }
        self.known = total;
        Some((new, rise))
    }
}

/// The tally state of one detector.
#[derive(Clone, Debug)]
pub struct Tally {
    spec: TallySpec,
    /// One per event kind of the banner's actions: actions that report one kind (a word in two
    /// forms) count together.
    kinds: Vec<Kind>,
    /// Steps taken, wrapping.
    now: u32,
    /// The events of confirmed badges that are not passed on yet, oldest first.
    waiting: VecDeque<Event>,
    /// Ticks until the next event may be passed on.
    hold: u16,
}

impl Tally {
    pub fn new(spec: TallySpec, actions: &[Action]) -> Self {
        let mut kinds: Vec<Kind> = Vec::with_capacity(actions.len());
        for action in actions {
            if !kinds.iter().any(|kind| kind.event == action.event) {
                kinds.push(Kind {
                    event: action.event,
                    born: [0; MAX_BADGES],
                    known: 0,
                    seen: 0,
                    score: 0.0,
                    rise: Rise::default(),
                });
            }
        }
        Self { spec, kinds, now: 0, waiting: VecDeque::with_capacity(MAX_WAITING), hold: 0 }
    }

    /// Whether it knows no badge, sees none come and has no event left to pass on.
    pub(crate) fn is_at_rest(&self) -> bool {
        self.waiting.is_empty()
            && self.kinds.iter().all(|kind| kind.known + kind.seen == 0 && kind.rise.ticks == 0)
    }

    /// One tick: the badges seen, each as its kind and its score (module doc). A kind none of
    /// the banner's actions reports counts nothing. Returns the event this tick passes on.
    pub fn step(
        &mut self,
        time: Timestamp,
        seen: impl IntoIterator<Item = (EventKind, f32)>,
    ) -> Option<Event> {
        self.now = self.now.wrapping_add(1);
        for kind in &mut self.kinds {
            (kind.seen, kind.score) = (0, 0.0);
        }
        for (event, score) in seen {
            if let Some(kind) = self.kinds.iter_mut().find(|kind| kind.event == event) {
                kind.seen += 1;
                kind.score = kind.score.max(score);
            }
        }
        for kind in &mut self.kinds {
            kind.expire(self.now, self.spec.life_ticks);
            let Some((new, rise)) = kind.count(time, self.now, self.spec) else { continue };
            let event = Event::new(kind.event.def(), rise.since, EventSource::Detector);
            let confidence = confidence_of(rise.best, self.spec.confidence_cap);
            for _ in 0..new.min(MAX_WAITING - self.waiting.len()) {
                self.waiting.push_back(Event { confidence, ..event });
            }
        }
        self.hold = self.hold.saturating_sub(1);
        if self.hold > 0 {
            return None;
        }
        let event = self.waiting.pop_front()?;
        self.hold = self.spec.fire_ticks;
        Some(event)
    }
}

#[cfg(test)]
mod tests;
