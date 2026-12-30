//! Pairing: a second source that only confirms and times the first one's events (rule
//! `detect`, DT-05). A pure, synchronous state machine, tested with event sequences.
//!
//! A profile may read one kind of event from two places of the HUD: VALORANT's kill shows as
//! the player's own tile in the kill feed (`crate::feed`) and as the banner's ring under the
//! crosshair (`crate::ring`, through `crate::fusion`). The feed is the source of the events:
//! the game marks only the player's own tiles, lists two kills of one moment as two tiles, and
//! its mark is the same for every weapon skin. The banner's side tells no event of its own. It
//! cannot tell the player's ring from a watched teammate's once the dead state has let one
//! through, a ring that returns when a menu closes is a second banner to the fusion, and a
//! skin's ring is art of that skin.
//! What it adds is the moment: a ring stands from the kill on, while a tile under the stream's
//! graphs reads only once it moved up.
//! - **Feed events pass.** Each one is passed on as it is offered.
//! - **Timed by the banner.** A feed event with an open event of its kind from the banner's
//!   side no more than `window` before or after it, or up to `late` before it (a tile read
//!   late), takes the earlier of the two times and the higher confidence; that banner event
//!   is closed. The nearest open event in time pairs first.
//! - **Banner events wait.** A banner event is kept open for a feed event to come, unless a
//!   feed event passed within `window` of it, whose moment it is (a ring that fires a second
//!   time after a flash, or the ring of a tile read first). It never leaves the pairing.
//! - An open banner event is forgotten once the events offered lie more than [`KEPT_WINDOWS`]
//!   times `late` after it, and the oldest gives way when [`OPEN`] are open; the same for the
//!   feed events kept to close a banner's.
//!
//! Its price: a kill whose tile the feed does not read is missed, even where its ring stood
//! \[measured\]. Nothing here knows what the sources are: the detector offers each source's events
//! as they fire. The state is two small arrays; an offer allocates nothing.

use bsp_model::event::{Confidence, Event, EventKind};
use bsp_model::time::{TimeSpan, Timestamp};

/// The events kept per source: our own bound, above the events of one window.
pub const OPEN: usize = 8;
/// An event is kept this many times `late` after its time.
pub const KEPT_WINDOWS: i64 = 4;

/// Which of the two sources an event comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The banner's side: a banner word or an emblem ring, through fusion or tally. It only
    /// times and confirms.
    Banner,
    /// The feed's marked entries: the events.
    Feed,
}

/// An event one source told and the other has not paired with yet.
#[derive(Clone, Copy, Debug)]
struct Kept {
    kind: EventKind,
    time: Timestamp,
    confidence: Confidence,
}

/// The pairing state of one detector.
#[derive(Clone, Debug)]
pub struct Pairing {
    window: TimeSpan,
    /// How far before the feed's event the banner's may lie (module doc, Timed by the banner);
    /// at least `window`.
    late: TimeSpan,
    /// The banner's open events and the feed's passed events, in no order.
    kept: [[Option<Kept>; OPEN]; 2],
}

const BANNER: usize = 0;
const FEED: usize = 1;

impl Pairing {
    pub fn new(window: TimeSpan, late: TimeSpan) -> Self {
        Self { window, late: late.max(window), kept: [[None; OPEN]; 2] }
    }

    /// Offers `event` of `source`. Returns the event to pass on (module doc): a feed event,
    /// timed by the banner's when one pairs; never a banner event.
    pub fn admit(&mut self, source: Source, event: &Event) -> Option<Event> {
        let kept = self.late.mul(KEPT_WINDOWS);
        for slot in self.kept.iter_mut().flatten() {
            if slot.is_some_and(|open| event.time.since(open.time) > kept) {
                *slot = None;
            }
        }
        let (window, late) = (self.window, self.late);
        let apart = |open: &Kept| event.time.since(open.time).abs();
        match source {
            Source::Banner => {
                let told = |open: &Kept| open.kind == event.kind && apart(open) <= window;
                if !self.kept[FEED].iter().flatten().any(told) {
                    self.keep(BANNER, event);
                }
                None
            }
            Source::Feed => {
                let pairs = |open: &Kept| {
                    let before = event.time.since(open.time);
                    open.kind == event.kind
                        && (apart(open) <= window || (TimeSpan::ZERO..=late).contains(&before))
                };
                let nearest = self.kept[BANNER]
                    .iter_mut()
                    .filter(|slot| slot.as_ref().is_some_and(pairs))
                    .min_by_key(|slot| slot.as_ref().map_or(i64::MAX, |open| apart(open).as_hns()));
                let timed = match nearest.and_then(Option::take) {
                    Some(banner) => Event {
                        time: event.time.min(banner.time),
                        confidence: event.confidence.max(banner.confidence),
                        ..*event
                    },
                    None => *event,
                };
                self.keep(FEED, &timed);
                Some(timed)
            }
        }
    }

    /// Whether none of the events it keeps can pair at `now` with one that comes.
    pub(crate) fn is_at_rest(&self, now: Timestamp) -> bool {
        self.kept.iter().flatten().flatten().all(|open| now.since(open.time) > self.late)
    }

    /// Keeps `event` among the events of `source`: at a free place, else at the place of the
    /// oldest.
    fn keep(&mut self, source: usize, event: &Event) {
        let places = self.kept.get_mut(source).map(|kept| kept.iter_mut());
        let place = places.and_then(|kept| {
            kept.min_by_key(|slot| slot.as_ref().map_or(i64::MIN, |open| open.time.as_hns()))
        });
        if let Some(place) = place {
            *place =
                Some(Kept { kind: event.kind, time: event.time, confidence: event.confidence });
        }
    }
}

#[cfg(test)]
mod tests;
