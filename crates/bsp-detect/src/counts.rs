//! The counts rule (rule `detect`, DT-03, DT-05): two numbers a game prints left and right of the
//! picture's middle, read off the picture and handed on as numbers, not as events.
//!
//! Counter-Strike 2 tells a player no live count of who is alive, and prints it: a figure and a
//! digit per side under the score, or a large digit beside the clock. What a number means is the
//! game's own code's to say (`bsp_integration::GsiTracker::seen`); this rule says which numbers
//! stand there and since when ([`Counts`]).
//!
//! Per tick, on the `ClassMasks` of the rule's region, whose classes are the profile's brightness
//! levels (every threshold from its [`CountsSpec`]):
//! 1. **Digits against masks.** A digit lights the cells its mask covers and leaves those around
//!    it dark, at the level that lies between the digit and the ground behind it; which level
//!    that is differs from picture to picture, so every level is tried. A digit counts when the
//!    lit share of its own cells minus that of the dark cells is at least `min_score`, and when
//!    of the cells only it or only another digit lights enough speak for it (`min_apart`), for
//!    every other digit: a 5 and a 6 differ in a handful of cells, and those decide. Where two
//!    levels show different digits as well as each other, or none is sure, the tick reads
//!    nothing.
//! 2. **The place is found, never set** ([`search`]). The game has more than one form of the row,
//!    a size the player sets and a picture that may be stretched, and none of it is in the frame's
//!    size alone. The rule tries every form, stretch and size on a copy of one tick, a piece per
//!    tick, and takes the place at which both numbers read best, when each scores at least
//!    `min_found`. It counts once a second look, on a later tick and again at every other place,
//!    ends there as well; until then no number is told. The place is kept until
//!    nothing was sure for `lost_ticks`; the search then runs again beside the old place, and
//!    whichever reads first stays. The place before it is kept too and read when the newer one
//!    reads nothing: the game shows a player with the large numbers the small ones while the
//!    scoreboard is held.
//! 3. **A number holds** after `confirm_ticks` sure ticks of it, not necessarily one after the
//!    other: a flash or a bright wall between them reads nothing and says nothing.
//! 4. **Both at one moment.** A change is told once both numbers were read at or after it, each
//!    with the frame that first showed it and the last that showed the one before
//!    (`bsp_model::detect::Count`): whoever counts knows how long the change may have been
//!    missed.
//!
//! [`CountsRule::rest`] forgets the numbers and keeps the place and the search: the caller looks
//! only while the numbers matter, and what stood there before the pause is no change.
//!
//! **Cost.** Everything is allocated in [`CountsRule::new`]; a tick allocates nothing. A tick
//! that reads costs a few thousand word operations, one that searches at most the bound of
//! [`search`].

pub mod glyph;
pub mod search;
#[cfg(test)]
mod tests;

use bsp_model::detect::{ClassMasks, Count, Counts};
use bsp_model::time::Timestamp;

use crate::profile::CountsSpec;
use glyph::{Laid, Read};
use search::{Found, Search};

/// The pictures a found place may not be read on before it is given up.
const TRIES: u8 = 8;

/// Both numbers of one tick; `None` where the side is not sure.
pub type Pair = [Option<u8>; 2];

/// A place the numbers are read at.
#[derive(Clone, Debug)]
struct Spot {
    found: Option<Found>,
    laid: [Laid; 2],
}

impl Spot {
    fn new() -> Self {
        Self { found: None, laid: [Laid::empty(), Laid::empty()] }
    }

    fn set(&mut self, spec: &CountsSpec, found: Found) {
        let form = &spec.forms[found.form];
        for ((laid, side), shift) in self.laid.iter_mut().zip(form.sides).zip(found.shift) {
            // The search laid the same numbers there.
            let _fits = laid.lay(form, side, &found.place, shift);
        }
        self.found = Some(found);
    }

    /// What the cells at the place read as; nothing without one.
    fn read(&self, spec: &CountsSpec, masks: &ClassMasks) -> [Option<Read>; 2] {
        if self.found.is_none() {
            return [None; 2];
        }
        [0, 1].map(|side: usize| self.laid[side].read(masks, spec, spec.min_score))
    }
}

/// One side's number over the ticks (module doc, 3).
#[derive(Clone, Copy, Debug, Default)]
struct Track {
    told: Option<Count>,
    /// The last tick that read the told number.
    seen: Option<Timestamp>,
    /// Another number, the tick it was first read on and the sure ticks of it.
    rival: Option<(u8, Timestamp, u16)>,
}

impl Track {
    /// One sure reading; true when the told number changed.
    fn step(&mut self, time: Timestamp, value: u8, confirm: u16) -> bool {
        if self.told.is_some_and(|told| told.value == value) {
            self.seen = Some(time);
            self.rival = None;
            return false;
        }
        let (since, ticks) = match self.rival {
            Some((rival, since, ticks)) if rival == value => (since, ticks + 1),
            _ => (time, 1),
        };
        if ticks < confirm {
            self.rival = Some((value, since, ticks));
            return false;
        }
        self.told = Some(Count { value, since, before: self.seen });
        self.seen = Some(time);
        self.rival = None;
        true
    }
}

/// The rule's state (module doc).
#[derive(Clone, Debug)]
pub struct CountsRule {
    spec: CountsSpec,
    /// The place the numbers are read at, and the one before it.
    spot: Spot,
    former: Spot,
    search: Search,
    /// Where the last search ended, until a second one agrees (module doc, 2).
    trial: Option<Found>,
    /// The searches since that found nothing.
    tries: u8,
    /// Ticks since both numbers were last sure at the place.
    unread: u16,
    tracks: [Track; 2],
    /// The first frame of a change not told yet.
    changed: Option<Timestamp>,
    last: Pair,
    reads: [Option<Read>; 2],
}

impl CountsRule {
    /// The rule on masks of `classes` colour classes.
    pub fn new(spec: &CountsSpec, classes: u8) -> Self {
        Self {
            search: Search::new(spec, classes),
            spec: spec.clone(),
            spot: Spot::new(),
            former: Spot::new(),
            trial: None,
            tries: 0,
            unread: 0,
            tracks: [Track::default(); 2],
            changed: None,
            last: [None; 2],
            reads: [None; 2],
        }
    }

    /// One tick; both numbers when one of them changed (module doc, 4).
    pub fn step(&mut self, time: Timestamp, masks: &ClassMasks) -> Option<Counts> {
        let region = &self.spec.region;
        if (masks.grid_w(), masks.grid_h()) != (region.grid_w, region.grid_h) {
            return None;
        }
        self.take(self.spot.read(&self.spec, masks));
        if self.last.iter().any(Option::is_none) {
            let former = self.former.read(&self.spec, masks);
            if former.iter().all(|read| read.is_some_and(|read| is_sure(&self.spec, read))) {
                std::mem::swap(&mut self.spot, &mut self.former);
                self.take(former);
            }
        }
        if self.last.iter().all(Option::is_some) {
            self.unread = 0;
            self.search.restart();
            self.trial = None;
        } else {
            self.unread = self.unread.saturating_add(1);
        }
        if self.spot.found.is_none() || self.unread >= self.spec.lost_ticks {
            self.look_for_a_place(masks);
        }
        self.note(time)
    }

    /// The caller stopped looking for a while: the numbers are forgotten, the place is kept and a
    /// search goes on where it was (module doc).
    pub fn rest(&mut self) {
        self.tracks = [Track::default(); 2];
        self.changed = None;
        self.take([None; 2]);
    }

    /// The form of the row the numbers are read in, by its name in the profile.
    pub fn form(&self) -> Option<&std::sync::Arc<str>> {
        self.spot.found.map(|found| &self.spec.forms[found.form].name)
    }

    /// The place the numbers are read at, for the evaluation.
    pub const fn found(&self) -> Option<Found> {
        self.spot.found
    }

    /// What the last tick read, for the evaluation.
    pub const fn last(&self) -> Pair {
        self.last
    }

    /// What the cells at the place looked like on the last tick, sure or not, for the evaluation.
    pub const fn reads(&self) -> [Option<Read>; 2] {
        self.reads
    }

    /// The search, whose place counts when a second one ends there, too (module doc, 2).
    fn look_for_a_place(&mut self, masks: &ClassMasks) {
        let found = self.search.step(&self.spec, masks, self.trial.as_ref());
        if !self.search.is_new() {
            return;
        }
        if let (Some(trial), Some(found)) = (self.trial, found)
            && trial.is_beside(&found)
        {
            std::mem::swap(&mut self.spot, &mut self.former);
            self.spot.set(&self.spec, found);
            self.unread = 0;
            self.trial = None;
            return;
        }
        // Another place reads better, or none: the trial gets a few pictures to prove itself.
        self.tries = if found.is_some() { 0 } else { self.tries + 1 };
        if found.is_some() || self.tries >= TRIES {
            self.trial = found;
        }
    }

    /// Takes what a tick's cells read as.
    fn take(&mut self, reads: [Option<Read>; 2]) {
        self.reads = reads;
        let sure = |read: Read| is_sure(&self.spec, read).then_some(read.value);
        self.last = reads.map(|read| read.and_then(sure));
    }

    /// Follows both numbers and tells a change once both were read since.
    fn note(&mut self, time: Timestamp) -> Option<Counts> {
        for (track, value) in self.tracks.iter_mut().zip(self.last) {
            let Some(value) = value else { continue };
            if track.step(time, value, self.spec.confirm_ticks) {
                let since = track.told.map_or(time, |told| told.since);
                self.changed = Some(self.changed.map_or(since, |changed| changed.max(since)));
            }
        }
        let changed = self.changed?;
        let is_settled =
            |track: &Track| track.rival.is_none() && track.seen.is_some_and(|seen| seen >= changed);
        let [left, right] = self.tracks;
        let counts = Counts { left: left.told?, right: right.told? };
        (is_settled(&left) && is_settled(&right)).then(|| {
            self.changed = None;
            counts
        })
    }
}

/// Whether a reading counts as a number (module doc, 1).
const fn is_sure(spec: &CountsSpec, read: Read) -> bool {
    read.score >= spec.min_score && read.apart >= spec.min_apart
}
