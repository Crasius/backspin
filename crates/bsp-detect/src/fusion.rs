//! Fusion: the rule's hit per tick becomes at most one event per banner (rule `detect`, DT-05).
//! A pure, synchronous state machine, tested with recorded tick sequences.
//!
//! A banner fades in over a few frames and stays readable for about 2.5 s, so a hit on one tick
//! means little and the same banner is seen on about 25 ticks at 10 Hz:
//! - **Fire.** `fire_ticks` consecutive hits fire one event, stamped with the banner's first hit
//!   (its appearance, not the moment the rule became sure): the first hit of the stretch of hits
//!   that leads to the firing run with no gap of `new_name_gap_ticks` or more. A banner over an
//!   explosion gave hits with single ticks missing for 2 s before three came in a row; stamped
//!   with that run, its event lay 2.1 s after the banner appeared.
//! - **Re-arm.** After `rearm_ticks` consecutive empty ticks the next banner is a new event,
//!   whatever it shows.
//! - **Next kill on a visible banner.** A banner at another place is a new event, with or without
//!   empty ticks before it: the contrast layout reads a banner while it fades, so the gap between
//!   two banners can be two ticks or none. The place is the left edge of the action word: the game
//!   centres the banner's line, so the word's left edge and the name's right edge lie mirrored
//!   about the middle of the region (their sum was 383 to 385 cells of 384 on every banner of the
//!   test clips), and another name moves the word by half the difference of the names' widths. The
//!   word's edge stayed within one cell of its place in the banner's clearest view from the first
//!   hit to the last, over any ground, while the name's own cells did not: a name over a surface of
//!   its colour read 4 to 8 cells wider after a gap, and its column profile changed with the
//!   ground. Banners compared by the name's width and profile fired twice on recoloured copies of
//!   four banners of the test clips. The price: two names whose banners are within
//!   `2 * word_shift + 1` cells of one width, shown one after the other, are one banner to this
//!   rule. A different action word (an `ELIMINATED` banner replacing an `ASSIST`) is a new event
//!   without a gap.
//! - **A banner does not outlive its life.** Two names of one width put their words at one
//!   place (about 1 in 20 pairs of the names on the test clips), and the game rebuilds the
//!   banner between two kills with 2 to 4 empty ticks, which a banner over busy ground shows
//!   too. What tells them apart is time: the game shows a banner for a fixed while, at most 33
//!   ticks from first hit to last on 646 banners. A hit at the banner's place more than
//!   `life_ticks` after the banner's first hit is therefore the next banner's; it is held to
//!   `fire_ticks` hits like any other banner and stamped with the first hit after the last
//!   gap, where the next banner appeared. A second kill inside the first banner's life so
//!   fires once its own banner has outlasted the first's, late but at its own time.
//! - **A lesser word is no other banner.** Where a profile ranks its actions, a word of a lower
//!   rank than the current banner's, read while that banner lives, changes nothing: the banner
//!   is neither seen nor gone on that tick. Battlefield 6 needs it twice. Its tags stand side by
//!   side, so a tick that loses `KILL` over bright ground reads the `DAMAGE ASSIST` beside it;
//!   and it counts on the tag that is there, `KILL` then `KILL x2`, so a tick that loses the
//!   count reads `KILL`. Taken as another banner, each such change that held for `fire_ticks`
//!   hits fired again: two kills gave three events. The
//!   word of a higher rank is another banner like any other word, the next event, held to
//!   `fire_ticks` views in a row like it: a count read on single ticks between views of its
//!   plain word fires nothing. Once the banner has outlived its life, a lesser word is a banner
//!   again.
//! - **Another banner must show `fire_ticks` times.** One view decides nothing. A word reads as
//!   another word for a tick: `REVIVE` scored 0.68 as `ASSIST` once in the middle of its banner,
//!   its run three cells further left, and since the word alone names the action, a banner that
//!   began again with that tick would fire a second time. So the hits that look like another banner
//!   (another word or another place) are held back; when `fire_ticks` of them that agree on word
//!   and place come in a row (gaps below `new_name_gap_ticks` allowed), they are the new banner's
//!   event, stamped with the first of them; one hit that matches the current banner ends the doubt
//!   and the banner goes on as the one it was.
//!
//! The confidence is the best word correlation of the firing run in percent, capped at
//! `confidence_cap`: a banner alone never claims certainty; a confirming second source raises
//! it (DT-05), today the kill marker around the crosshair (`crate::marker`), which also gives
//! the event the kill's own time in place of the banner's (`crate::detector`).
//!
//! The state is a few counters; a step allocates nothing.

use bsp_model::event::{Confidence, Event, EventKind, EventSource};
use bsp_model::time::Timestamp;

use crate::profile::FusionSpec;

/// What the rule saw on one tick.
#[derive(Clone, Copy, Debug)]
pub struct Observation {
    pub event: EventKind,
    /// The action's index in the profile.
    pub action: u8,
    /// The action's rank in the profile.
    pub rank: u8,
    /// The word's correlation with its mask.
    pub score: f32,
    /// The first column of the action word.
    pub word_left: u16,
}

/// The fusion state of one detector.
#[derive(Clone, Debug)]
pub struct Fusion {
    spec: FusionSpec,
    /// Consecutive ticks with a hit.
    run: u16,
    /// Consecutive ticks without one.
    quiet: u16,
    /// Whether the current banner may still fire.
    armed: bool,
    /// The current banner's action, from its first hit.
    action: Option<u8>,
    /// The rank of the current banner's action.
    rank: u8,
    /// Where the current banner's word begins.
    place: Place,
    /// Steps taken, wrapping; the step of the current banner's first hit; and the step and
    /// time of the first hit after the last gap.
    now: u32,
    born: u32,
    stretch: (u32, Timestamp),
    /// The first hit of the stretch of hits the firing run belongs to, and its best score.
    since: Timestamp,
    best: f32,
    /// The hits that look like another banner than the current one (module doc).
    doubt: Doubt,
}

/// What a hit is of.
enum Banner {
    /// The current banner, or the first one.
    Same,
    /// Another banner: a new event.
    Other,
    /// A hit that looks like another banner, not yet `fire_ticks` times.
    Doubted,
    /// A word of a lower rank than the current banner's: the banner goes on, unread this tick.
    Lesser,
}

/// The held-back hits that look like another banner than the current one.
#[derive(Clone, Copy, Debug, Default)]
struct Doubt {
    hits: u16,
    since: Timestamp,
    best: f32,
    /// The word and the place the held-back hits agree on.
    action: u8,
    place: Place,
    /// The step their banner began at.
    born: u32,
}

/// The column the left edge of one banner's word begins at: where the banner's best view saw it. A
/// faint or half-covered view reads the edge a cell off to either side (on a recoloured copy:
/// 94, 94, 95, 94, then 93 on four fading ticks), so the views are held to the clearest one, not to
/// each other.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    left: u16,
    /// The word's correlation in the view that gave `left`.
    score: f32,
}

impl Place {
    const fn at(left: u16, score: f32) -> Self {
        Self { left, score }
    }

    /// Whether a word beginning at `left` is within `shift` columns of the banner's.
    const fn holds(self, left: u16, shift: u16) -> bool {
        self.left.abs_diff(left) <= shift
    }

    /// Takes a view of the banner: a clearer one than every view before gives its place.
    fn see(&mut self, left: u16, score: f32, shift: u16) {
        if self.holds(left, shift) && score > self.score {
            *self = Self::at(left, score);
        }
    }
}

impl Fusion {
    pub fn new(spec: &FusionSpec) -> Self {
        Self {
            spec: *spec,
            run: 0,
            quiet: spec.rearm_ticks,
            armed: true,
            action: None,
            rank: 0,
            place: Place::default(),
            now: 0,
            born: 0,
            stretch: (0, Timestamp::default()),
            since: Timestamp::default(),
            best: 0.0,
            doubt: Doubt::default(),
        }
    }

    /// One tick: the rule's observation or none. Returns the event this tick fires.
    pub fn step(&mut self, time: Timestamp, seen: Option<Observation>) -> Option<Event> {
        self.now = self.now.wrapping_add(1);
        let Some(seen) = seen else {
            self.quiet = self.quiet.saturating_add(1);
            self.run = 0;
            if self.quiet >= self.spec.new_name_gap_ticks {
                self.doubt.hits = 0;
            }
            if self.quiet >= self.spec.rearm_ticks {
                self.armed = true;
                self.action = None;
            }
            return None;
        };
        let after_gap = self.quiet >= self.spec.new_name_gap_ticks;
        self.quiet = 0;
        if after_gap {
            self.stretch = (self.now, time);
        }
        let changed = match self.banner_of(time, &seen) {
            Banner::Same => false,
            Banner::Other => true,
            Banner::Doubted | Banner::Lesser => return None,
        };
        if changed {
            // A banner too short to fire is dropped with its run.
            self.armed = true;
            self.run = self.doubt.hits.saturating_sub(1);
        }
        if changed {
            (self.action, self.place) = (Some(seen.action), self.doubt.place);
            self.rank = seen.rank;
            self.born = self.doubt.born;
        } else if self.action.is_none() {
            self.born = self.now;
            (self.action, self.place) = (Some(seen.action), Place::at(seen.word_left, seen.score));
            self.rank = seen.rank;
        }
        self.place.see(seen.word_left, seen.score, self.spec.word_shift);
        if self.doubt.hits > 0 {
            (self.since, self.best) = (self.doubt.since, self.doubt.best);
            self.doubt.hits = 0;
        } else if changed || after_gap {
            (self.since, self.best) = (time, seen.score);
        }
        self.run = self.run.saturating_add(1);
        self.best = self.best.max(seen.score);
        if !self.armed || self.run < self.spec.fire_ticks {
            return None;
        }
        self.armed = false;
        let event = Event::new(seen.event.def(), self.since, EventSource::Detector);
        Some(Event { confidence: self.confidence(), ..event })
    }

    /// Whether the last banner is gone for so long that the next one is a new event.
    pub(crate) const fn is_at_rest(&self) -> bool {
        self.action.is_none()
    }

    /// Which banner `seen` belongs to; counts the hits that look like another one (module doc).
    fn banner_of(&mut self, time: Timestamp, seen: &Observation) -> Banner {
        let Some(action) = self.action else { return Banner::Same };
        let shift = self.spec.word_shift;
        let outlived = self.now.wrapping_sub(self.born) > u32::from(self.spec.life_ticks);
        if seen.rank < self.rank && !outlived {
            return Banner::Lesser;
        }
        if action == seen.action && self.place.holds(seen.word_left, shift) && !outlived {
            self.doubt.hits = 0;
            return Banner::Same;
        }
        // A banner that outlived the current one began with the stretch of hits it is seen in,
        // when a gap lies between the two.
        let (born, since) = match self.stretch {
            (step, first) if outlived && step.wrapping_sub(self.born) > 0 => (step, first),
            _ => (self.now, time),
        };
        let doubted = self.doubt.hits > 0
            && self.doubt.action == seen.action
            && self.doubt.place.holds(seen.word_left, shift);
        if !doubted {
            self.doubt = Doubt {
                hits: 0,
                born,
                since,
                best: seen.score,
                action: seen.action,
                place: Place::at(seen.word_left, seen.score),
            };
        }
        self.doubt.place.see(seen.word_left, seen.score, shift);
        self.doubt.hits += 1;
        self.doubt.best = self.doubt.best.max(seen.score);
        if self.doubt.hits < self.spec.fire_ticks { Banner::Doubted } else { Banner::Other }
    }

    fn confidence(&self) -> Confidence {
        confidence_of(self.best, self.spec.confidence_cap)
    }
}

/// A word correlation as a confidence: its percent, at most `cap`.
pub(crate) fn confidence_of(score: f32, cap: u8) -> Confidence {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=100 first"
    )]
    let percent = (score * 100.0).round().clamp(0.0, 100.0) as u8;
    Confidence::from_percent(percent.min(cap))
}

#[cfg(test)]
mod rank_tests;
#[cfg(test)]
mod tests;
