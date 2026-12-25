//! The library's view of the user's collections: what every collection shows over the clips the
//! page holds ([`Index`]), the rule line's words and edits ([`rules`]), the quick-add popover's
//! rows ([`quick`]) and a filter saved as a collection ([`saved`]). No egui here; the definitions
//! themselves are `bsp_model::collection`.
//!
//! - **One evaluation per change** (RS-PERF-01). [`Index::update`] compares a stamp (the model's
//!   version, the definitions' version, the day, which ends "the last N days", and the language, in
//!   which the kinds and the Collection list are worded) and builds the
//!   clips' facts and two evaluations only when it moved: one with each collection's
//!   sub-collections (the rail's counts, and the wall of a collection whose switch is on) and one
//!   without (the wall of a collection whose switch is off). A frame that changes nothing reads
//!   the counts it holds.
//! - **Members as clip ids.** An evaluation's indices point into `Model::shown` as it was at the
//!   build; [`Index::members`] turns one collection's into a set of ids for the derived view,
//!   which asks again only when the picked collection, its switch or the index changed.
//! - **The words of a clip's moments** come from the kinds the library's clips describe themselves
//!   by, gathered at the same build: a rule names "kills" as the clips do.

pub mod quick;
pub mod rules;
pub mod saved;

use std::collections::{HashMap, HashSet};

use bsp_i18n::{Language, language};
use bsp_model::clip::kinds::MarkerKind;
use bsp_model::collection::{ClipFacts, CollectionId, Collections, Evaluation, Query};
use bsp_model::ids::ClipId;
use bsp_model::time::WallTime;

use super::Model;
use super::choices::{Choice, Options};
use super::filter::{Field, Pick};
use super::words::Day;

/// What the index was built from: the model's version, the definitions' version, the day and the
/// language.
type Stamp = (u64, u64, Day, &'static Language);

/// What every collection shows now (module doc).
#[derive(Default)]
pub struct Index {
    stamp: Option<Stamp>,
    /// The ids of `Model::shown` at the build, in its order: what the evaluations index.
    ids: Vec<ClipId>,
    with_subs: Evaluation,
    direct: Evaluation,
    /// Every kind the library's clips describe, once per id: a rule's words.
    kinds: Vec<MarkerKind>,
    /// How many clips each collection holds by the user's hand: the rule line's "and 1 added by
    /// hand".
    by_hand: HashMap<CollectionId, usize>,
    /// Rises with every build.
    version: u64,
}

impl Index {
    /// Brings the index up to `model` and `collections` (whose changes `defs` counts) at `now`
    /// on `today`; true when it was built anew.
    pub fn update(
        &mut self,
        model: &Model,
        (collections, defs): (&Collections, u64),
        (today, now): (Day, WallTime),
    ) -> bool {
        let stamp = (model.version(), defs, today, language());
        if self.stamp == Some(stamp) {
            return false;
        }
        let shown = model.shown();
        let facts: Vec<ClipFacts<'_>> = shown
            .iter()
            .map(|entry| ClipFacts::new(&entry.sidecar, &entry.video_path, model.is_here(entry.id)))
            .collect();
        self.with_subs = Evaluation::new(collections, &facts, Query::at(now));
        let direct = Query { now, with_sub_collections: false };
        self.direct = Evaluation::new(collections, &facts, direct);
        self.ids = shown.iter().map(|entry| entry.id).collect();
        self.by_hand.clear();
        for id in shown.iter().flat_map(|entry| &entry.sidecar.collections) {
            *self.by_hand.entry(*id).or_insert(0) += 1;
        }
        self.kinds.clear();
        for kind in shown.iter().flat_map(|entry| &entry.sidecar.kinds) {
            if !self.kinds.iter().any(|held| held.id == kind.id) {
                self.kinds.push(kind.clone());
            }
        }
        self.stamp = Some(stamp);
        self.version += 1;
        true
    }

    /// Rises with every build: the derived view asks for members again after it.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// How many clips `id` shows with its sub-collections: the number beside its row.
    pub fn count(&self, id: CollectionId) -> usize {
        self.with_subs.count(id)
    }

    /// The clips `id` shows, with its sub-collections' clips when `with_subs`.
    pub fn members(&self, id: CollectionId, with_subs: bool) -> HashSet<ClipId> {
        let evaluation = if with_subs { &self.with_subs } else { &self.direct };
        evaluation.clips(id).iter().filter_map(|&index| self.ids.get(index).copied()).collect()
    }

    /// How many clips hold `id` by the user's hand.
    pub fn by_hand(&self, id: CollectionId) -> usize {
        self.by_hand.get(&id).copied().unwrap_or(0)
    }

    /// Every kind the library's clips describe (module doc).
    pub fn kinds(&self) -> &[MarkerKind] {
        &self.kinds
    }

    /// The filter's Collection list: every collection in the tree's order, named by its path,
    /// with its count; the first row is "All collections".
    pub fn options(&self, collections: &Collections) -> Option<Options> {
        if collections.is_empty() {
            return None;
        }
        let values = collections
            .walk()
            .into_iter()
            .map(|(_, held)| {
                let label = collections.path_name(held.id());
                let count = self.count(held.id());
                Choice {
                    pick: Pick::Collection(held.id()),
                    key: label.to_lowercase(),
                    label,
                    count,
                    count_text: count.to_string(),
                }
            })
            .collect();
        Some(Options { field: Field::Collection, any: Field::Collection.any_label(), values })
    }
}

#[cfg(test)]
mod tests;
