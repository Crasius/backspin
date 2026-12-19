//! The user's collections of clips: named folders in a tree, any depth, that a clip
//! belongs to by the user's hand, by a saved filter, or both. A clip belongs to any number of
//! collections.
//!
//! - **Two homes.** The tree (names, parents, the order among siblings, filters, when each was
//!   last used) is one library-wide definitions file, [`Collections`] (`bsp_store::collections`
//!   writes it). A clip's manual membership is a list of collection ids in its own sidecar
//!   (`Sidecar::collections`), the way its tags are, so it travels with the clip through a
//!   rename, a move and an add-on's copy of the sidecar.
//! - **Ids** ([`CollectionId`]) are 128 bits made the way a clip's id is made: they are never
//!   reused, also not after the definitions file was lost, so an id an old sidecar still holds
//!   can never name a new collection.
//! - **Deleting** a collection deletes the definitions of its subtree and touches no clip. The
//!   ids its clips still hold are ignored on read (every reader looks them up in the tree) and
//!   dropped the next time that sidecar's membership is written ([`member::cleaned`]); there is
//!   no pass that rewrites every sidecar.
//! - **What a collection shows** ([`eval`]): its manual members, every clip its filter matches,
//!   and, unless the query turns it off, the clips of its sub-collections. A collection with a
//!   filter and no manual members is a "smart" one; the model knows no separate kind.
//!
//! - [`tree`]: the definitions and every change of them, each refused with its reason.
//! - [`filter`]: a saved query over the facts the library index holds for each clip.
//! - [`eval`]: what every collection shows over a library, with the counts of a tree.
//! - [`member`]: a clip's own list of collection ids.
//! - [`suggest`]: the quick-add popover's suggestions.

pub mod eval;
pub mod filter;
pub mod member;
pub mod suggest;
pub mod tree;

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub use eval::{ClipFacts, Evaluation, Membership, Query, membership};
pub use filter::ClipFilter;
pub use member::Edit;
pub use suggest::suggestions;
pub use tree::{Collection, Collections, Refusal};

use crate::ids::ClipId;
use crate::time::Clock;

/// The id of a collection (module doc, Ids). Written as 32 lowercase hex digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CollectionId(u128);

impl CollectionId {
    /// A new id from the clock: the bits of a new clip id, which mix the wall time, the QPC time
    /// and a process-wide counter, so two calls never return the same id.
    pub fn new(clock: &dyn Clock) -> Self {
        Self(ClipId::new(clock).as_u128())
    }

    pub const fn from_u128(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }
}

impl fmt::Display for CollectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl FromStr for CollectionId {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        u128::from_str_radix(s, 16).map(Self)
    }
}

impl Serialize for CollectionId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CollectionId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod filter_tests;
#[cfg(test)]
mod tests;
