//! What every collection shows over a library, computed in one pass over its clips (module doc
//! of [`super`], What a collection shows).
//!
//! - **One pass.** For each clip the collections it is in directly (its sidecar's known ids and
//!   every filter it matches) are found, and with sub-collections included each of those and its
//!   ancestors take the clip once. So the cost is clips times (filters plus the depth of the
//!   tree), never clips times collections times their subtrees. The caller builds the facts once
//!   per scan ([`ClipFacts::new`]) and the evaluation once per change of the library, the
//!   definitions or the day (rule `rust`, RS-PERF-01); our own budget is 20 ms for 10,000 clips
//!   on the release build.
//! - **Indices** into the caller's slice of facts, ascending, so nothing is copied and the
//!   caller sorts them as its wall does.
//! - **Ids a sidecar holds that no collection has** (a deleted one) are ignored here.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::Path;

use super::CollectionId;
use super::tree::Collections;
use crate::clip::tally::Tally;
use crate::clip::{ClipPlace, PlaceKind, Sidecar};
use crate::time::WallTime;

/// What a filter reads of one clip (`super::filter`, What a field reads), made once per scan.
#[derive(Debug)]
pub struct ClipFacts<'a> {
    pub sidecar: &'a Sidecar,
    /// The clip's video file, whose name tells an older clip's facets.
    pub video_path: &'a Path,
    /// The title the library shows ([`Sidecar::shown_title`]), lower case.
    pub title: String,
    /// Where the clip is; `None` for a clip nowhere whole.
    pub place: Option<PlaceKind>,
    /// The counts of its markers, made at the first event rule that asks.
    tally: OnceCell<Tally<'a>>,
}

impl<'a> ClipFacts<'a> {
    /// The facts of a clip whose video is on this PC when `video_here`.
    pub fn new(sidecar: &'a Sidecar, video_path: &'a Path, video_here: bool) -> Self {
        Self {
            sidecar,
            video_path,
            title: sidecar.shown_title().to_lowercase(),
            place: ClipPlace::of(video_here, &sidecar.copies).map(|place| place.kind()),
            tally: OnceCell::new(),
        }
    }

    pub(super) fn tally(&self) -> &Tally<'a> {
        let sidecar: &'a Sidecar = self.sidecar;
        self.tally.get_or_init(|| Tally::of(&sidecar.markers, &sidecar.kinds))
    }
}

/// How an evaluation reads the tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query {
    /// The moment "the last N days" ends at.
    pub now: WallTime,
    /// Whether a collection shows the clips of its sub-collections too (on by default).
    pub with_sub_collections: bool,
}

impl Query {
    /// At `now`, with sub-collections.
    pub const fn at(now: WallTime) -> Self {
        Self { now, with_sub_collections: true }
    }
}

/// What every collection shows (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evaluation {
    slot_of: HashMap<CollectionId, usize>,
    /// Per collection, in the order of [`Collections::all`]: indices into the facts, ascending.
    clips: Vec<Vec<usize>>,
}

impl Evaluation {
    /// Every collection of `collections` over `facts`, read as `query` says.
    pub fn new(collections: &Collections, facts: &[ClipFacts<'_>], query: Query) -> Self {
        let all = collections.all();
        let slot_of: HashMap<CollectionId, usize> =
            all.iter().enumerate().map(|(slot, held)| (held.id(), slot)).collect();
        let parent_slot: Vec<Option<usize>> = all
            .iter()
            .map(|held| held.parent().and_then(|parent| slot_of.get(&parent).copied()))
            .collect();
        let filtered: Vec<(usize, &super::ClipFilter)> = all
            .iter()
            .enumerate()
            .filter_map(|(slot, held)| held.filter().map(|filter| (slot, filter)))
            .collect();
        let mut fill = Fill {
            clips: vec![Vec::new(); all.len()],
            last_taken: vec![None; all.len()],
            parent_slot: query.with_sub_collections.then_some(parent_slot),
        };
        let mut direct: Vec<usize> = Vec::new();
        for (index, clip) in facts.iter().enumerate() {
            direct.clear();
            let own = clip.sidecar.collections.iter();
            direct.extend(own.filter_map(|id| slot_of.get(id).copied()));
            let matched = filtered.iter().filter(|(_, filter)| filter.matches(clip, query.now));
            direct.extend(matched.map(|&(slot, _)| slot));
            for &slot in &direct {
                fill.take(index, slot);
            }
        }
        Self { slot_of, clips: fill.clips }
    }

    /// The clips `id` shows, as indices into the facts, ascending; none for an unknown id.
    pub fn clips(&self, id: CollectionId) -> &[usize] {
        let slot = self.slot_of.get(&id);
        slot.and_then(|&slot| self.clips.get(slot)).map_or(&[], Vec::as_slice)
    }

    /// How many clips `id` shows: the number beside a row of the tree.
    pub fn count(&self, id: CollectionId) -> usize {
        self.clips(id).len()
    }
}

/// The lists an evaluation fills.
struct Fill {
    clips: Vec<Vec<usize>>,
    /// The clip each collection took last, so a clip enters each collection once.
    last_taken: Vec<Option<usize>>,
    /// Each collection's parent's slot, when a collection shows its sub-collections' clips.
    parent_slot: Option<Vec<Option<usize>>>,
}

impl Fill {
    /// Puts clip `index` into the collection at `slot` and, with sub-collections, into each of
    /// its ancestors. An ancestor that took the clip already has its own ancestors done too.
    fn take(&mut self, index: usize, slot: usize) {
        let mut at = Some(slot);
        // Bounded by the tree's size: the definitions hold no cycle, this only makes sure.
        for _ in 0..self.clips.len() {
            let Some(here) = at else { break };
            let Some(taken) = self.last_taken.get_mut(here) else { break };
            if *taken == Some(index) {
                break;
            }
            *taken = Some(index);
            if let Some(list) = self.clips.get_mut(here) {
                list.push(index);
            }
            at = self.parent_slot.as_ref().and_then(|parents| parents.get(here).copied().flatten());
        }
    }
}

/// The collections one clip is in, for its details and the quick-add popover's ticks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Membership {
    /// By the user's hand: the ids its sidecar holds that a collection has, in its order.
    pub manual: Vec<CollectionId>,
    /// By a filter, in the order of [`Collections::all`]; a collection may be in both lists.
    pub matched: Vec<CollectionId>,
}

/// The collections `clip` is in directly, at `now` (sub-collections do not carry a clip up
/// here: this is where the clip itself was put).
pub fn membership(collections: &Collections, clip: &ClipFacts<'_>, now: WallTime) -> Membership {
    let manual = super::member::cleaned(&clip.sidecar.collections, collections);
    let matched = collections
        .all()
        .iter()
        .filter(|held| held.filter().is_some_and(|filter| filter.matches(clip, now)))
        .map(super::tree::Collection::id)
        .collect();
    Membership { manual, matched }
}
