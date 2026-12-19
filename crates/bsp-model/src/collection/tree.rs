//! The definitions of the user's collections: one flat list in which each collection names its
//! parent, so the file stays plain and a move rewrites one entry.
//!
//! - **The order among siblings** is their order in the list; the order of collections with
//!   different parents means nothing. A move takes the moved one out and puts it before the
//!   sibling at the wanted place, or after the last one.
//! - **A name** ([`collection_name`]) is trimmed, has no control characters and 1 to
//!   [`MAX_NAME_CHARS`] characters (our own limit: a row of the tree stays one line), and no
//!   sibling has it in any case: "Aces" and "aces" cannot stand side by side, while two parents
//!   may each hold an "Aces".
//! - **Every change is checked** and refused with its reason ([`Refusal`]): an unknown id, a
//!   name rule, a move into the collection itself or one of its own sub-collections. A refused
//!   change leaves the definitions as they were.
//! - **A hand-edited or damaged file** still loads ([`Collections`]'s reading): a second entry of
//!   an id goes, a missing or cyclic parent makes the entry a root, a bad name becomes
//!   "Collection" and a name a sibling holds gets " (2)", " (3)", ..., so every rule above holds
//!   for what the app works with.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use super::CollectionId;
use super::filter::ClipFilter;
use crate::time::{Clock, WallTime};

/// The longest name in characters (module doc).
pub const MAX_NAME_CHARS: usize = 64;
/// The version of the definitions file; it rises only when an older reader would misread it.
pub const DEFINITIONS_VERSION: u32 = 1;
/// What a nameless entry of a damaged file is called.
const FALLBACK_NAME: &str = "Collection";

/// One collection's definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    id: CollectionId,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<CollectionId>,
    /// The saved query whose clips the collection shows beside its manual members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filter: Option<ClipFilter>,
    /// When the user last added clips to it by hand ([`super::suggest`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    used: Option<WallTime>,
}

impl Collection {
    pub const fn id(&self) -> CollectionId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn parent(&self) -> Option<CollectionId> {
        self.parent
    }

    pub const fn filter(&self) -> Option<&ClipFilter> {
        self.filter.as_ref()
    }

    pub const fn used(&self) -> Option<WallTime> {
        self.used
    }
}

/// Why a change of the definitions was refused (module doc, Every change is checked).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No collection has this id (deleted meanwhile).
    Unknown(CollectionId),
    /// Nothing is left of the name once it is trimmed.
    EmptyName,
    /// The name has more than [`MAX_NAME_CHARS`] characters.
    NameTooLong,
    /// A sibling has this name, in any case; the sibling's own spelling.
    NameTaken(String),
    /// A move into the collection itself or one of its own sub-collections.
    Cycle,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(_) => f.write_str("This collection no longer exists."),
            Self::EmptyName => f.write_str("A collection needs a name."),
            Self::NameTooLong => {
                write!(f, "A collection's name has at most {MAX_NAME_CHARS} characters.")
            }
            Self::NameTaken(name) => write!(f, "\"{name}\" is already here."),
            Self::Cycle => f.write_str(
                "A collection cannot go inside itself or one of its own sub-collections.",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// `raw` as a collection's name (module doc, A name), or why it cannot be one.
pub fn collection_name(raw: &str) -> Result<String, Refusal> {
    let kept: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let name = kept.trim();
    match name.chars().count() {
        0 => Err(Refusal::EmptyName),
        n if n > MAX_NAME_CHARS => Err(Refusal::NameTooLong),
        _ => Ok(name.to_owned()),
    }
}

/// The definitions of every collection (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredCollections")]
pub struct Collections {
    version: u32,
    collections: Vec<Collection>,
}

impl Default for Collections {
    fn default() -> Self {
        Self { version: DEFINITIONS_VERSION, collections: Vec::new() }
    }
}

/// The file as it is read, before [`Collections::repaired`].
#[derive(Deserialize)]
struct StoredCollections {
    #[serde(default)]
    collections: Vec<Collection>,
}

impl From<StoredCollections> for Collections {
    fn from(stored: StoredCollections) -> Self {
        Self::repaired(stored.collections)
    }
}

impl Collections {
    /// Every collection: siblings in their order, parents not necessarily before children.
    pub fn all(&self) -> &[Collection] {
        &self.collections
    }

    pub fn len(&self) -> usize {
        self.collections.len()
    }

    pub fn is_empty(&self) -> bool {
        self.collections.is_empty()
    }

    pub fn get(&self, id: CollectionId) -> Option<&Collection> {
        self.collections.iter().find(|held| held.id == id)
    }

    pub fn contains(&self, id: CollectionId) -> bool {
        self.get(id).is_some()
    }

    /// The children of `parent` (`None`: the roots), in their order.
    pub fn children(&self, parent: Option<CollectionId>) -> impl Iterator<Item = &Collection> {
        self.collections.iter().filter(move |held| held.parent == parent)
    }

    /// The tree depth first, each collection with its depth (0 for a root): the rows of the
    /// collections page and its sidebar.
    pub fn walk(&self) -> Vec<(usize, &Collection)> {
        let mut rows = Vec::with_capacity(self.collections.len());
        let mut stack: Vec<(usize, &Collection)> =
            self.children(None).map(|root| (0, root)).collect();
        stack.reverse();
        while let Some((depth, collection)) = stack.pop() {
            rows.push((depth, collection));
            let first = stack.len();
            stack.extend(self.children(Some(collection.id)).map(|child| (depth + 1, child)));
            stack.get_mut(first..).into_iter().for_each(<[_]>::reverse);
        }
        rows
    }

    /// The parents of `id`, nearest first. Bounded by the number of collections, so a cycle a
    /// caller could not make anyway ends.
    pub fn ancestors(&self, id: CollectionId) -> impl Iterator<Item = &Collection> {
        let mut next = self.get(id).and_then(|held| held.parent);
        std::iter::from_fn(move || {
            let parent = self.get(next?)?;
            next = parent.parent;
            Some(parent)
        })
        .take(self.collections.len())
    }

    /// The names from the root down to `id`, joined by " / ": how a suggestion names a
    /// collection whose name another parent holds too.
    pub fn path_name(&self, id: CollectionId) -> String {
        let Some(own) = self.get(id) else { return String::new() };
        let mut names: Vec<&str> = self.ancestors(id).map(Collection::name).collect();
        names.reverse();
        names.push(own.name());
        names.join(" / ")
    }

    /// `id` and every collection below it.
    pub fn subtree(&self, id: CollectionId) -> Vec<CollectionId> {
        if !self.contains(id) {
            return Vec::new();
        }
        let mut found = vec![id];
        let mut index = 0;
        while let Some(&at) = found.get(index) {
            found.extend(self.children(Some(at)).map(Collection::id));
            index += 1;
        }
        found
    }

    /// A new collection named `name` under `parent`, after its siblings; its new id.
    pub fn create(
        &mut self,
        clock: &dyn Clock,
        name: &str,
        parent: Option<CollectionId>,
    ) -> Result<CollectionId, Refusal> {
        if let Some(parent) = parent.filter(|&parent| !self.contains(parent)) {
            return Err(Refusal::Unknown(parent));
        }
        let name = self.free_name(name, parent, None)?;
        let mut id = CollectionId::new(clock);
        while self.contains(id) {
            id = CollectionId::new(clock);
        }
        self.collections.push(Collection { id, name, parent, filter: None, used: None });
        Ok(id)
    }

    pub fn rename(&mut self, id: CollectionId, name: &str) -> Result<(), Refusal> {
        let parent = self.get(id).ok_or(Refusal::Unknown(id))?.parent;
        let name = self.free_name(name, parent, Some(id))?;
        self.with(id, |held| held.name = name)
    }

    /// Puts `id` under `parent` (`None`: a root) at `place` among its new siblings, counted
    /// without itself; a place past the last puts it last. Refused when `parent` is `id` or
    /// below it, or holds a sibling of the same name.
    pub fn move_to(
        &mut self,
        id: CollectionId,
        parent: Option<CollectionId>,
        place: usize,
    ) -> Result<(), Refusal> {
        let name = self.get(id).ok_or(Refusal::Unknown(id))?.name.clone();
        if let Some(parent) = parent {
            if !self.contains(parent) {
                return Err(Refusal::Unknown(parent));
            }
            if parent == id || self.ancestors(parent).any(|above| above.id == id) {
                return Err(Refusal::Cycle);
            }
        }
        self.sibling_named(&name, parent, Some(id))
            .map_or(Ok(()), |taken| Err(Refusal::NameTaken(taken.name.clone())))?;
        let at =
            self.collections.iter().position(|held| held.id == id).ok_or(Refusal::Unknown(id))?;
        let mut moved = self.collections.remove(at);
        moved.parent = parent;
        let before = self.children(parent).nth(place).map(Collection::id);
        let index = before
            .and_then(|before| self.collections.iter().position(|held| held.id == before))
            .unwrap_or(self.collections.len());
        self.collections.insert(index, moved);
        Ok(())
    }

    /// Deletes `id` and everything below it; the ids deleted. Clips stay as they are (module
    /// doc of [`super`], Deleting).
    pub fn delete(&mut self, id: CollectionId) -> Result<Vec<CollectionId>, Refusal> {
        let gone = self.subtree(id);
        if gone.is_empty() {
            return Err(Refusal::Unknown(id));
        }
        let gone_set: HashSet<CollectionId> = gone.iter().copied().collect();
        self.collections.retain(|held| !gone_set.contains(&held.id));
        Ok(gone)
    }

    /// Sets the collection's filter; an empty one ([`ClipFilter::is_empty`]) or `None` clears
    /// it, since a filter that narrows nothing would put every clip in the collection.
    pub fn set_filter(
        &mut self,
        id: CollectionId,
        filter: Option<ClipFilter>,
    ) -> Result<(), Refusal> {
        let filter = filter.map(ClipFilter::cleaned).filter(|filter| !filter.is_empty());
        self.with(id, |held| held.filter = filter)
    }

    /// Notes that the user added clips to `id` by hand at `at`.
    pub fn mark_used(&mut self, id: CollectionId, at: WallTime) -> Result<(), Refusal> {
        self.with(id, |held| held.used = Some(at))
    }

    fn with(
        &mut self,
        id: CollectionId,
        change: impl FnOnce(&mut Collection),
    ) -> Result<(), Refusal> {
        let held = self.collections.iter_mut().find(|held| held.id == id);
        held.map(change).ok_or(Refusal::Unknown(id))
    }

    /// `raw` as a name no sibling under `parent` holds, other than `own`.
    fn free_name(
        &self,
        raw: &str,
        parent: Option<CollectionId>,
        own: Option<CollectionId>,
    ) -> Result<String, Refusal> {
        let name = collection_name(raw)?;
        match self.sibling_named(&name, parent, own) {
            Some(taken) => Err(Refusal::NameTaken(taken.name.clone())),
            None => Ok(name),
        }
    }

    fn sibling_named(
        &self,
        name: &str,
        parent: Option<CollectionId>,
        own: Option<CollectionId>,
    ) -> Option<&Collection> {
        let lower = name.to_lowercase();
        let mut siblings = self.children(parent).filter(|held| Some(held.id) != own);
        siblings.find(|held| held.name.to_lowercase() == lower)
    }

    /// The definitions a file holds, made to keep every rule (module doc, A hand-edited or
    /// damaged file).
    fn repaired(stored: Vec<Collection>) -> Self {
        let mut seen = HashSet::new();
        let mut list: Vec<Collection> =
            stored.into_iter().filter(|held| seen.insert(held.id)).collect();
        for held in &mut list {
            held.name = collection_name(&held.name).unwrap_or_else(|_| FALLBACK_NAME.to_owned());
            held.filter = held.filter.take().map(ClipFilter::cleaned).filter(|f| !f.is_empty());
        }
        let mut repaired = Self { version: DEFINITIONS_VERSION, collections: Vec::new() };
        // Each entry joins with its parent checked against those already in, so a missing
        // parent and a cycle both end in a root; a parent listed later is joined in a later round.
        let mut pending = list;
        loop {
            let before = pending.len();
            let (ready, waiting): (Vec<_>, Vec<_>) = pending
                .into_iter()
                .partition(|held| held.parent.is_none_or(|parent| repaired.contains(parent)));
            for held in ready {
                repaired.join_repaired(held);
            }
            pending = waiting;
            if pending.is_empty() {
                break;
            }
            if pending.len() == before {
                for mut held in pending {
                    held.parent = None;
                    repaired.join_repaired(held);
                }
                break;
            }
        }
        repaired
    }

    /// Adds `held` with a name no sibling holds yet.
    fn join_repaired(&mut self, mut held: Collection) {
        let base = held.name.clone();
        let mut n = 2_u32;
        while self.sibling_named(&held.name, held.parent, None).is_some() {
            let suffix = format!(" ({n})");
            let room = MAX_NAME_CHARS.saturating_sub(suffix.chars().count());
            held.name =
                format!("{}{suffix}", base.chars().take(room).collect::<String>().trim_end());
            n = n.saturating_add(1);
        }
        self.collections.push(held);
    }
}
