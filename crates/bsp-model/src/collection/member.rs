//! A clip's own list of collections (`Sidecar::collections`): the ids of the collections the
//! user put it in by hand, each once, in the order they were added. Only the app writes it.
//!
//! Every change of the list ([`Edit::apply`]) also drops the ids no collection has any more (a
//! deleted collection's, module doc of [`super`], Deleting), so a sidecar sheds them the next
//! time its membership is written, without a pass over the whole library.

use super::CollectionId;
use super::tree::Collections;

/// One change of a clip's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Add(CollectionId),
    Remove(CollectionId),
}

impl Edit {
    /// `list` with the change made and every unknown id dropped (module doc).
    pub fn apply(self, list: &[CollectionId], known: &Collections) -> Vec<CollectionId> {
        let mut kept = cleaned(list, known);
        match self {
            Self::Add(id) => {
                if known.contains(id) && !kept.contains(&id) {
                    kept.push(id);
                }
            }
            Self::Remove(id) => kept.retain(|held| *held != id),
        }
        kept
    }

    /// Whether the change would leave `list`'s membership as it is (the clip is already in,
    /// or already out): such a clip's sidecar is not written.
    pub fn changes_nothing(self, list: &[CollectionId]) -> bool {
        match self {
            Self::Add(id) => list.contains(&id),
            Self::Remove(id) => !list.contains(&id),
        }
    }
}

/// The ids of `list` that a collection of `known` has, each once, in their order.
pub fn cleaned(list: &[CollectionId], known: &Collections) -> Vec<CollectionId> {
    let mut kept: Vec<CollectionId> = Vec::with_capacity(list.len());
    for &id in list {
        if known.contains(id) && !kept.contains(&id) {
            kept.push(id);
        }
    }
    kept
}
