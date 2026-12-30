//! The detector the engine ticks: a profile's rules plus fusion, fed with the class masks of the
//! profile's regions at up to 10 Hz (rule `detect`, DT-04).
//!
//! The engine reduces each frame it converts anyway to one `ClassMasks` per region of
//! [`Profile::regions`] (the GPU pass in `bsp-gpu`, or `bsp_model::detect::reduce` on the CPU in
//! `tools/detect-eval`) and calls [`Detector::tick`] with them. The tick allocates nothing and
//! returns the event it fires, if any; the trigger policy in `bsp-policy` decides what becomes a
//! clip (DT-02).
//!
//! What stands between the banner rule and the event is the profile's choice ([`Fuse`]): a game
//! that shows one banner at a time has it followed ([`crate::fusion`]), a game whose badges stand
//! side by side has them counted ([`crate::tally`]). Everything after that, the dead state and the
//! kill marker, is the same for both.
//!
//! While the profile's dead-state rule ([`crate::dead`]) holds, the banner on screen is a watched
//! teammate's: an event fusion fires then is dropped, and fusion still counts the banner as
//! fired, so it does not fire later when the state ends.
//!
//! The game shows a teammate's banner as it switches to that teammate, and the banner can be
//! readable a tick or two before the dead-state elements are: the header fades in beside it. So an
//! event of a profile with a dead-state rule waits `settle_ticks` ticks before it is passed on, and
//! is dropped when the state begins in that time. It keeps its banner's time. The contrast layout
//! read a watched assist from its first faint tick and fired one tick before the header's check
//! held, on three recoloured copies; the colour classes had read it three ticks later.
//!
//! A kill is stamped with the moment it happened, not with its banner. The game shows
//! its banners one after another, so a kill's banner can come seconds after the kill; the mark
//! around the crosshair comes with the kill ([`crate::marker`]). An event whose kind is the
//! marker's or counts as it (a headshot under a kill marker; `crate::profile::Confirmed`, resolved
//! when the profile loads, so the tick compares no id) takes the time of the latest marker seen
//! before its banner, and the confidence of an event a second source confirmed (DT-05); without
//! a marker it keeps the banner's time. Markers seen while the player is dead are a watched
//! teammate's and are not kept.
//!
//! A profile with an emblem ring ([`crate::ring`]) feeds the fusion the ring's hit on a tick
//! the banner reads no word of a higher rank, so a ring and a banner word that show one event
//! together are one banner to the fusion, and a word that counts on (a higher rank) names it.
//! A profile may have the ring alone and no banner (VALORANT's, which reads no word of any
//! language): then the ring is the fusion's only banner, and the first region is the first
//! dead-state check's.
//!
//! A profile that counts its words may add a disc row ([`crate::disc`]): the tally then
//! counts one item per disc of a kind (named by the word in it, else by its colours) plus one
//! per word that lies in no disc, so a badge counts once whichever of its cues the tick reads.
//!
//! A profile with a feed ([`crate::feed`]) has a second source beside all of the above: the
//! entries of a list the game marks as the player's own. Its events do not pass the dead
//! state, since the game marks no entry of a watched teammate, and they meet the banner side's
//! events, after the dead state, in the pairing ([`crate::pair`]): the feed is then the source
//! of the events, and the banner's side only times a feed event it saw first; a moment only
//! the banner's side saw is no event. Two events of one
//! tick leave one a tick, at most [`MAX_OUT`] waiting (a further one is dropped; the pairing
//! and the feed's own queue never hand over that many at once).
//!
//! A detector **at rest** ([`Detector::is_at_rest`]) remembers nothing it saw: no banner, badge or
//! entry it told or is about to tell, no mark a banner may still come for, no watched teammate. A
//! new detector in its place, of these rules or of newer ones, tells no moment twice and misses
//! none. Numbers are no moments: it may know some, and the new one reads them anew.
//!
//! A profile with counts ([`crate::counts`]) reads two numbers beside all of the above, or alone:
//! they are no events and pass nothing of it. [`Detector::take_counts`] hands on the last tick's
//! change, and [`Detector::rest`] tells the rule that nobody looked for a while.

use std::collections::VecDeque;

use bsp_model::detect::{ClassMasks, Counts};
use bsp_model::event::{Confidence, Event};
use bsp_model::time::Timestamp;

use crate::banner::{BannerHit, BannerRule};
use crate::counts::CountsRule;
use crate::dead::{DeadRule, Reading};
use crate::disc::{Disc, DiscRule};
use crate::feed::{Feed, FeedReading, FeedRule};
use crate::fusion::{Fusion, Observation};
use crate::marker::{Cues, MarkerReading, MarkerRule};
use crate::pair::{Pairing, Source};
use crate::profile::{FeedSpec, Fuse, MarkerSpec, Profile};
use crate::ring::{RingReading, RingRule};
use crate::tally::Tally;

/// The most events that wait to leave the detector, one a tick (module doc).
pub const MAX_OUT: usize = 8;

/// An event and when its banner was first seen: the event's own time unless a kill marker gave
/// it an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fired {
    pub event: Event,
    pub banner: Timestamp,
}

/// The kill marker's rule, the markers it saw and its reading of the last tick.
#[derive(Clone, Debug)]
struct Marker {
    spec: MarkerSpec,
    rule: MarkerRule,
    cues: Cues,
    reading: MarkerReading,
}

impl Marker {
    fn new(spec: &MarkerSpec) -> Self {
        Self {
            spec: *spec,
            rule: MarkerRule::new(spec),
            cues: Cues::default(),
            reading: MarkerReading::default(),
        }
    }

    /// One tick on the marker's masks; a marker seen while the player lives is kept.
    fn step(&mut self, time: Timestamp, masks: Option<&ClassMasks>, dead: bool) {
        self.reading = masks.map_or_else(MarkerReading::default, |masks| self.rule.scan(masks));
        if self.reading.holds && !dead {
            self.cues.note(time, self.reading.start, self.spec.debounce);
        }
    }

    /// `event` at its marker's time and confidence, when its kind is or counts as the marker's
    /// and it has one.
    fn stamp(&mut self, event: Event) -> Event {
        if !self.spec.confirms.holds(event.kind) {
            return event;
        }
        let Some(time) = self.cues.claim(event.time, self.spec.lookback) else { return event };
        let confidence = event.confidence.as_percent().max(self.spec.confidence);
        Event { time, confidence: Confidence::from_percent(confidence), ..event }
    }
}

/// The feed's rule and entries, its reading of the last tick, the pairing with the banner
/// side's events, and the events that wait to leave (module doc).
#[derive(Clone, Debug)]
struct Fed {
    rule: FeedRule,
    feed: Feed,
    reading: FeedReading,
    pairing: Pairing,
    out: VecDeque<Fired>,
}

impl Fed {
    fn new(spec: &FeedSpec) -> Self {
        Self {
            rule: FeedRule::new(spec),
            feed: Feed::new(spec),
            reading: FeedReading::default(),
            pairing: Pairing::new(spec.pair, spec.late),
            out: VecDeque::with_capacity(MAX_OUT),
        }
    }

    /// Offers `fired` of `source` to the pairing; what it passes on waits to leave, at the time
    /// the pairing gave it.
    fn offer(&mut self, source: Source, fired: Option<Fired>) {
        let Some(fired) = fired else { return };
        if let Some(event) = self.pairing.admit(source, &fired.event)
            && self.out.len() < MAX_OUT
        {
            self.out.push_back(Fired { event, banner: event.time });
        }
    }

    /// One tick: the masks of the feed's region and the banner side's event after the dead
    /// state. Returns the event that leaves on this tick.
    fn step(
        &mut self,
        time: Timestamp,
        masks: Option<&ClassMasks>,
        banner: Option<Fired>,
    ) -> Option<Fired> {
        self.reading = masks.map_or_else(FeedReading::default, |masks| self.rule.scan(masks));
        self.offer(Source::Banner, banner);
        let entry = self.feed.step(time, &self.reading);
        self.offer(Source::Feed, entry.map(|event| Fired { event, banner: event.time }));
        self.out.pop_front()
    }

    fn is_at_rest(&self, now: Timestamp) -> bool {
        self.out.is_empty() && self.feed.is_at_rest() && self.pairing.is_at_rest(now)
    }

    /// The next event that still waits, when the frames ended: `banner` first, the banner
    /// side's event that waited for the dead state to settle.
    fn finish(&mut self, banner: Option<Fired>) -> Option<Fired> {
        self.offer(Source::Banner, banner);
        while self.out.is_empty()
            && let Some(event) = self.feed.finish()
        {
            self.offer(Source::Feed, Some(Fired { event, banner: event.time }));
        }
        self.out.pop_front()
    }
}

/// The counts rule and what it told on the last tick.
#[derive(Clone, Debug)]
struct Counted {
    rule: CountsRule,
    told: Option<Counts>,
}

/// The state machine behind the banner rule (module doc).
#[derive(Clone, Debug)]
enum Machine {
    Banner(Fusion),
    Tally(Tally),
}

/// The detector of one game profile.
#[derive(Clone, Debug)]
pub struct Detector {
    /// The banner rule; `None` for a profile that reads only its emblem ring.
    rule: Option<BannerRule>,
    dead: Option<DeadRule>,
    marker: Option<Marker>,
    ring: Option<(RingRule, RingReading)>,
    discs: Option<DiscRule>,
    fed: Option<Fed>,
    counted: Option<Counted>,
    /// `None` for a profile that only reads numbers.
    machine: Option<Machine>,
    last: Option<BannerHit>,
    /// The fired event that waits for the dead state to settle, and the ticks it still waits.
    waiting: Option<(Fired, u16)>,
    fired: Option<Fired>,
    suppressed: Option<Fired>,
}

impl Detector {
    pub fn new(profile: &Profile) -> Self {
        let actions = profile.banner().map_or(&[][..], |banner| banner.actions.as_slice());
        Self {
            rule: profile.banner().map(BannerRule::new),
            dead: profile.dead().map(DeadRule::new),
            marker: profile.marker().map(Marker::new),
            ring: profile.ring().map(|spec| (RingRule::new(spec), RingReading::default())),
            discs: profile.discs().map(DiscRule::new),
            fed: profile.feed().map(Fed::new),
            counted: profile.counts().map(|spec| {
                let classes = u8::try_from(profile.classes().len()).unwrap_or(u8::MAX);
                Counted { rule: CountsRule::new(spec, classes), told: None }
            }),
            machine: profile.fuse().map(|fuse| match fuse {
                Fuse::Banner(spec) => Machine::Banner(Fusion::new(spec)),
                Fuse::Tally(spec) => Machine::Tally(Tally::new(*spec, actions)),
            }),
            last: None,
            waiting: None,
            fired: None,
            suppressed: None,
        }
    }

    /// One tick at `time` with the masks of the profile's regions, in [`Profile::regions`]
    /// order. Masks of another grid count as an empty tick for their rule.
    pub fn tick(&mut self, time: Timestamp, masks: &[ClassMasks]) -> Option<Event> {
        let (banner, rest) = match self.rule.as_mut() {
            Some(rule) => {
                masks.split_first().map_or((None, masks), |(b, rest)| (Some((rule, b)), rest))
            }
            None => (None, masks),
        };
        let checks = self.dead.as_ref().map_or(0, |rule| rule.readings().len()).min(rest.len());
        let (checks, mut rest) = rest.split_at(checks);
        // The next region's masks for a rule the profile has, in the profile's order.
        let mut next = |is_there: bool| {
            let (first, others) = rest.split_first().filter(|_| is_there)?;
            rest = others;
            Some(first)
        };
        let marker_masks = next(self.marker.is_some());
        let ring_masks = next(self.ring.is_some());
        let disc_masks = next(self.discs.is_some());
        let feed_masks = next(self.fed.is_some());
        if let Some(counted) = self.counted.as_mut() {
            counted.told = next(true).and_then(|masks| counted.rule.step(time, masks));
        }
        let ring = self.ring.as_mut().and_then(|(rule, reading)| {
            *reading = ring_masks.map_or_else(RingReading::default, |masks| rule.scan(masks));
            let spec = rule.spec();
            reading.holds.then(|| Observation {
                event: spec.event,
                // The ring is the action after the banner's last.
                action: u8::MAX,
                rank: spec.rank,
                score: reading.score(spec.sectors),
                word_left: 0,
            })
        });
        let fired = match &mut self.machine {
            None => None,
            Some(Machine::Banner(fusion)) => {
                self.last = banner.and_then(|(rule, banner)| rule.scan(banner));
                let seen = self.last.map(|hit| Observation {
                    event: hit.event,
                    action: hit.action,
                    rank: hit.rank,
                    score: hit.score,
                    word_left: hit.layout.word.left,
                });
                let seen = match (seen, ring) {
                    (Some(word), Some(ring)) if word.rank <= ring.rank => Some(ring),
                    (seen, ring) => seen.or(ring),
                };
                fusion.step(time, seen)
            }
            // A profile that counts its words has no ring (the loader refuses one).
            Some(Machine::Tally(tally)) => {
                let words = banner.map_or(&[][..], |(rule, banner)| rule.words(banner));
                self.last =
                    words.iter().copied().reduce(|a, b| if b.score > a.score { b } else { a });
                if let (Some(rule), Some(masks)) = (self.discs.as_mut(), disc_masks) {
                    rule.scan(masks);
                }
                let discs = self.discs.as_ref();
                let found = discs.map_or(&[][..], DiscRule::found);
                let of_discs = found.iter().filter_map(|disc| discs?.kind(disc, words));
                let alone = words
                    .iter()
                    .filter(|word| !discs.is_some_and(|rule| rule.covers(word)))
                    .map(|word| (word.event, word.score));
                tally.step(time, of_discs.chain(alone))
            }
        };
        let dead = self.dead.as_mut().is_some_and(|rule| rule.step(checks));
        if let Some(marker) = self.marker.as_mut() {
            marker.step(time, marker_masks, dead);
        }
        let fired = fired.map(|event| {
            let banner = event.time;
            let event = self.marker.as_mut().map_or(event, |marker| marker.stamp(event));
            Fired { event, banner }
        });
        let settled = self.settle(fired, dead);
        self.fired = match self.fed.as_mut() {
            Some(fed) => fed.step(time, feed_masks, settled),
            None => settled,
        };
        self.fired.map(|fired| fired.event)
    }

    /// The event to pass on this tick: `fired` once it has waited for the dead state to settle
    /// (module doc), nothing while the player is dead.
    fn settle(&mut self, fired: Option<Fired>, dead: bool) -> Option<Fired> {
        let Some(settle) = self.dead.as_ref().map(DeadRule::settle_ticks) else { return fired };
        // Fusion fires at most every `fire_ticks` ticks and the loader holds `settle_ticks` to
        // that, so an event never meets another one waiting.
        let waited = self.waiting.take().map(|(event, left)| (event, left.saturating_sub(1)));
        let (due, waiting) = match (waited, fired) {
            (Some((event, 0)), fired) => (Some(event), fired.map(|event| (event, settle))),
            (Some(waiting), _) => (None, Some(waiting)),
            (None, Some(event)) if settle == 0 => (Some(event), None),
            (None, fired) => (None, fired.map(|event| (event, settle))),
        };
        self.suppressed = None;
        if dead {
            self.suppressed = due.or(waiting.map(|(event, _)| event));
            return None;
        }
        self.waiting = waiting;
        due
    }

    /// The frames ended: the next event that still waits, for the dead state to settle, which
    /// did not begin, or to leave behind another (a profile with a feed; ask until `None`).
    /// A recording that ends goes without them; the evaluation of a clip asks.
    pub fn finish(&mut self) -> Option<Fired> {
        let settling = self.waiting.take().map(|(event, _)| event);
        match self.fed.as_mut() {
            Some(fed) => fed.finish(settling),
            None => settling,
        }
    }

    /// Whether it remembers nothing at `now` of what it saw (module doc).
    pub fn is_at_rest(&self, now: Timestamp) -> bool {
        let has_told = match &self.machine {
            None => true,
            Some(Machine::Banner(fusion)) => fusion.is_at_rest(),
            Some(Machine::Tally(tally)) => tally.is_at_rest(),
        };
        let marked = |own: &Marker| own.cues.are_past(now, own.spec.lookback);
        self.waiting.is_none()
            && has_told
            && self.dead.as_ref().is_none_or(DeadRule::is_at_rest)
            && self.marker.as_ref().is_none_or(marked)
            && self.fed.as_ref().is_none_or(|fed| fed.is_at_rest(now))
    }

    /// Both numbers when the last tick saw one change, once (module doc).
    pub fn take_counts(&mut self) -> Option<Counts> {
        self.counted.as_mut().and_then(|counted| counted.told.take())
    }

    /// The counts rule, for the form it reads and the evaluation; `None` without one.
    pub fn counts(&self) -> Option<&CountsRule> {
        self.counted.as_ref().map(|counted| &counted.rule)
    }

    /// Nobody looked for a while: the numbers read before are no change (module doc).
    pub fn rest(&mut self) {
        if let Some(counted) = self.counted.as_mut() {
            counted.rule.rest();
            counted.told = None;
        }
    }

    /// The event the last tick passed on, with its banner's time, for the evaluation.
    pub const fn last_fired(&self) -> Option<Fired> {
        self.fired
    }

    /// The kill marker rule's reading of the last tick; `None` without such a rule.
    pub fn marker_reading(&self) -> Option<MarkerReading> {
        self.marker.as_ref().map(|marker| marker.reading)
    }

    /// The discs of the last tick; empty without a disc row.
    pub fn last_discs(&self) -> &[Disc] {
        self.discs.as_ref().map_or(&[], DiscRule::found)
    }

    /// The emblem ring rule's reading of the last tick; `None` without such a rule.
    pub fn ring_reading(&self) -> Option<RingReading> {
        self.ring.as_ref().map(|(_, reading)| *reading)
    }

    /// The feed rule's reading of the last tick; `None` without such a rule.
    pub fn feed_reading(&self) -> Option<FeedReading> {
        self.fed.as_ref().map(|fed| fed.reading)
    }

    /// The rule's hit of the last tick, for the evaluation's diagnostics: the banner, or the
    /// best-scoring word of a profile that counts its words.
    pub const fn last_hit(&self) -> Option<BannerHit> {
        self.last
    }

    /// Every word the rule read on the last tick, for the evaluation's diagnostics: the banner,
    /// or all the words of a profile that counts them; none without a banner rule.
    pub fn last_words(&self) -> &[BannerHit] {
        match self.machine {
            None | Some(Machine::Banner(_)) => self.last.as_slice(),
            Some(Machine::Tally(_)) => self.rule.as_ref().map_or(&[], BannerRule::last_words),
        }
    }

    /// Whether the last tick saw the player dead.
    pub fn is_dead(&self) -> bool {
        self.dead.as_ref().is_some_and(DeadRule::is_dead)
    }

    /// The dead-state checks' readings of the last tick, in the profile's order; empty without a
    /// dead-state rule.
    pub fn dead_readings(&self) -> &[Reading] {
        self.dead.as_ref().map_or(&[], DeadRule::readings)
    }

    /// The event the last tick dropped because the player was dead.
    pub const fn last_suppressed(&self) -> Option<Fired> {
        self.suppressed
    }
}

#[cfg(test)]
mod badge_tests;
#[cfg(test)]
mod feed_tests;
#[cfg(test)]
mod marker_tests;
#[cfg(test)]
mod measure_tests;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod watched_tests;
