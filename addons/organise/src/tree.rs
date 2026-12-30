//! The user's collections: one flat list in which each names its parent, siblings in their order.
//!
//! - **A name** is trimmed, has 1 to [`MOST_CHARS`] characters, and no sibling has it in any case.
//! - **Every change is checked** and refused with its reason ([`Refusal`]); a refused change
//!   leaves the tree as it was.
//! - **What was read** may hold anything, somebody may have written into the file: [`Tree::join`]
//!   puts what has a lost or circular parent at the top and numbers a taken name, " (2)".
//! - **The file** is the one every Backspin keeps, so nothing here is left out of it or added.

use std::collections::HashSet;
use std::fmt;
use std::hash::BuildHasher;
use std::str::FromStr;

use backspin::prelude::*;
use backspin::serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use backspin::words::in_english;

use crate::rules::{Rules, remove_repeats};

/// The longest name: a line of the rail stays one line.
pub const MOST_CHARS: usize = 64;

/// A collection's id, 32 hex digits on the disk. It is never used again, so an id a clip still
/// holds cannot come to mean another collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id(pub u128);

impl Id {
    fn new() -> Self {
        let half = |salt: u8| {
            let random = std::hash::RandomState::new();
            u128::from(random.hash_one((app::now().0, salt)))
        };
        Self(half(0) << 64 | half(1))
    }
}

impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:032x}", self.0)
    }
}

impl FromStr for Id {
    type Err = std::num::ParseIntError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        u128::from_str_radix(text, 16).map(Self)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(de::Error::custom)
    }
}

/// One collection.
#[data]
pub struct Collection {
    pub id: Id,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
    /// Shows what these match, beside the clips put into it by hand.
    #[serde(default, rename = "filter", skip_serializing_if = "Option::is_none")]
    pub rules: Option<Rules>,
    /// When the user last put clips into it by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<Time>,
}

/// Why a change was refused, in the user's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Gone,
    NoName,
    TooLong,
    Taken(String),
    IntoItself,
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => formatter.write_str(t!("collection.unknown")),
            Self::NoName => formatter.write_str(t!("collection.empty")),
            Self::TooLong => formatter.write_str(&t!("collection.long", most = MOST_CHARS)),
            Self::Taken(name) => formatter.write_str(&t!("collection.taken", name)),
            Self::IntoItself => formatter.write_str(t!("collection.cycle")),
        }
    }
}

impl std::error::Error for Refusal {}

type Changed<T = ()> = Result<T, Refusal>;

/// All collections. See the module.
#[data]
#[serde(from = "TreeOnDisk")]
pub struct Tree {
    version: u32,
    pub collections: Vec<Collection>,
}

/// The version of the file; it rises only when an older reader would misread it.
const VERSION: u32 = 1;

impl Default for Tree {
    fn default() -> Self {
        Self { version: VERSION, collections: Vec::new() }
    }
}

/// As it lies on the disk.
#[data]
#[derive(Default)]
#[serde(default)]
struct TreeOnDisk {
    collections: Vec<Collection>,
}

impl From<TreeOnDisk> for Tree {
    fn from(on_disk: TreeOnDisk) -> Self {
        let mut tree = Self::default();
        tree.join(on_disk.collections);
        tree
    }
}

impl Tree {
    pub fn get(&self, id: Id) -> Option<&Collection> {
        self.collections.iter().find(|collection| collection.id == id)
    }

    fn get_mut(&mut self, id: Id) -> Changed<&mut Collection> {
        let mut collections = self.collections.iter_mut();
        collections.find(|collection| collection.id == id).ok_or(Refusal::Gone)
    }

    /// Its place in the list of all collections.
    pub fn position(&self, id: Id) -> Option<usize> {
        self.collections.iter().position(|collection| collection.id == id)
    }

    /// The collections in `parent`, or those at the top.
    pub fn children(&self, parent: Option<Id>) -> impl Iterator<Item = &Collection> {
        self.collections.iter().filter(move |collection| collection.parent == parent)
    }

    /// `id` and what it is in, the nearest first.
    pub fn up_from(&self, id: Id) -> impl Iterator<Item = &Collection> {
        let first = self.get(id);
        std::iter::successors(first, |collection| self.get(collection.parent?))
            .take(self.collections.len())
    }

    /// `Finals / Aces`
    pub fn path(&self, id: Id) -> String {
        let mut names: Vec<&str> =
            self.up_from(id).map(|collection| collection.name.as_str()).collect();
        names.reverse();
        names.join(" / ")
    }

    /// Everything inside `id`, at any depth.
    pub fn all_inside(&self, id: Id) -> Vec<&Collection> {
        let mut found: Vec<&Collection> = self.children(Some(id)).collect();
        let mut next = 0;
        while let Some(collection) = found.get(next) {
            found.extend(self.children(Some(collection.id)));
            next += 1;
        }
        found
    }

    /// Those used last first, then the others by their names.
    pub fn by_last_use(&self) -> Vec<&Collection> {
        let mut collections: Vec<&Collection> = self.collections.iter().collect();
        collections.sort_by_cached_key(|collection| {
            let name = collection.name.to_lowercase();
            let path = self.path(collection.id).to_lowercase();
            (std::cmp::Reverse(collection.used), name, path)
        });
        collections
    }

    pub fn create(&mut self, parent: Option<Id>, name: &str) -> Changed<Id> {
        if parent.is_some_and(|parent| self.get(parent).is_none()) {
            return Err(Refusal::Gone);
        }
        let name = self.free_name(name, parent, None)?;
        let id = Id::new();
        self.collections.push(Collection { id, name, parent, rules: None, used: None });
        Ok(id)
    }

    /// [`Tree::create`] with a number behind the name when it is taken.
    pub fn create_numbered(&mut self, parent: Option<Id>, name: &str) -> Changed<Id> {
        let mut numbered = name.to_owned();
        let mut number = 1;
        loop {
            match self.create(parent, &numbered) {
                Err(Refusal::Taken(_)) if number <= self.collections.len() => {
                    number += 1;
                    numbered = format!("{name} {number}");
                }
                created_or_refused => return created_or_refused,
            }
        }
    }

    pub fn rename(&mut self, id: Id, name: &str) -> Changed {
        let parent = self.get(id).ok_or(Refusal::Gone)?.parent;
        let name = self.free_name(name, parent, Some(id))?;
        self.get_mut(id)?.name = name;
        Ok(())
    }

    /// Puts `id` onto, before or after `target`.
    pub fn put(&mut self, id: Id, spot: Spot, target: Id) -> Changed {
        if spot == Spot::On {
            return self.move_to(id, Some(target), usize::MAX);
        }
        let parent = self.get(target).ok_or(Refusal::Gone)?.parent;
        let siblings: Vec<Id> = self.children(parent).map(|sibling| sibling.id).collect();
        let mut others = siblings.into_iter().filter(|sibling| *sibling != id);
        let target_place = others.position(|sibling| sibling == target).unwrap_or(0);
        let place = if spot == Spot::After { target_place + 1 } else { target_place };
        self.move_to(id, parent, place)
    }

    /// Puts `id` into `parent` at `place` among those there without itself; a place past the last
    /// puts it last.
    fn move_to(&mut self, id: Id, parent: Option<Id>, place: usize) -> Changed {
        let collection = self.get(id).ok_or(Refusal::Gone)?;
        if let Some(parent) = parent {
            self.get(parent).ok_or(Refusal::Gone)?;
            if self.up_from(parent).any(|outer| outer.id == id) {
                return Err(Refusal::IntoItself);
            }
        }
        self.free_name(&collection.name, parent, Some(id))?;

        let old_position = self.position(id).ok_or(Refusal::Gone)?;
        let mut moved = self.collections.remove(old_position);
        moved.parent = parent;
        let next_sibling = self.children(parent).nth(place).map(|sibling| sibling.id);
        let new_position = next_sibling.and_then(|sibling| self.position(sibling));
        self.collections.insert(new_position.unwrap_or(self.collections.len()), moved);
        Ok(())
    }

    /// Takes out `id` and everything in it. No clip is touched.
    pub fn delete(&mut self, id: Id) -> Changed<HashSet<Id>> {
        self.get(id).ok_or(Refusal::Gone)?;
        let mut deleted: HashSet<Id> =
            self.all_inside(id).iter().map(|collection| collection.id).collect();
        deleted.insert(id);
        self.collections.retain(|collection| !deleted.contains(&collection.id));
        Ok(deleted)
    }

    /// Rules that narrow nothing would show every clip, so they are none.
    pub fn set_rules(&mut self, id: Id, rules: Rules) -> Changed {
        self.get_mut(id)?.rules = Some(rules.cleaned()).filter(|rules| !rules.is_empty());
        Ok(())
    }

    pub fn mark_used(&mut self, id: Id, at: Time) -> Changed {
        self.get_mut(id)?.used = Some(at);
        Ok(())
    }

    /// Where a typed name would make a new one, and its name: `Raw` for `For video / Raw` goes into
    /// `For video` when that is there. `None` for nothing, and for a name that is there already,
    /// anywhere when it was typed without a path.
    pub fn wanted_collection(&self, typed: &str) -> Option<(Option<Id>, String)> {
        let typed = typed.trim();
        let typed_inside = typed
            .rsplit_once('/')
            .and_then(|(path, name)| Some((self.id_at_path(path)?, name.trim())));
        let (parent, name) = match typed_inside {
            Some((parent, name)) => (Some(parent), name),
            None => (None, typed),
        };

        let lower_name = name.to_lowercase();
        let has_name = |collection: &Collection| collection.name.to_lowercase() == lower_name;
        let is_taken = if parent.is_some() {
            self.children(parent).any(has_name)
        } else {
            self.collections.iter().any(has_name)
        };
        if name.is_empty() || is_taken {
            return None;
        }
        Some((parent, name.to_owned()))
    }

    /// The collection a user means with `for video / raw`, in any case.
    fn id_at_path(&self, typed: &str) -> Option<Id> {
        let path = typed.trim().to_lowercase();
        let mut collections = self.collections.iter();
        let found =
            collections.find(|collection| self.path(collection.id).to_lowercase() == path)?;
        Some(found.id)
    }

    /// `ids` without those no collection has any more, each once.
    pub fn known_ids(&self, ids: &[Id]) -> Vec<Id> {
        let mut known: Vec<Id> = ids.iter().copied().filter(|id| self.get(*id).is_some()).collect();
        remove_repeats(&mut known);
        known
    }

    /// Takes in collections from elsewhere, in their order, behind the ones that are here.
    fn join(&mut self, others: Vec<Collection>) {
        let mut seen = HashSet::new();
        let mut waiting: Vec<Collection> =
            others.into_iter().filter(|collection| seen.insert(collection.id)).collect();
        loop {
            let count_before = waiting.len();
            let has_its_parent = |collection: &Collection| {
                collection.parent.is_none_or(|parent| self.get(parent).is_some())
            };
            let (ready, still_waiting): (Vec<_>, Vec<_>) =
                waiting.into_iter().partition(has_its_parent);
            for collection in ready {
                self.join_collection(collection);
            }
            waiting = still_waiting;
            // What is left has a parent that is lost or in a circle.
            if waiting.len() == count_before {
                break;
            }
        }
        for collection in waiting {
            self.join_collection(Collection { parent: None, ..collection });
        }
    }

    fn join_collection(&mut self, collection: Collection) {
        let whole_name =
            cleaned_name(&collection.name).unwrap_or_else(|_| in_english(nameless).to_owned());
        let mut name = whole_name.clone();
        let mut number = 2;
        while matches!(self.free_name(&name, collection.parent, None), Err(Refusal::Taken(_))) {
            let end = format!(" ({number})");
            let start: String = whole_name.chars().take(MOST_CHARS - end.len()).collect();
            name = format!("{}{end}", start.trim_end());
            number += 1;
        }
        let rules = collection.rules.map(Rules::cleaned).filter(|rules| !rules.is_empty());
        self.collections.push(Collection { name, rules, ..collection });
    }

    /// `raw` as a name nothing in `parent` has, except the collection `renamed` itself.
    fn free_name(&self, raw: &str, parent: Option<Id>, renamed: Option<Id>) -> Changed<String> {
        let name = cleaned_name(raw)?;
        let lower_name = name.to_lowercase();
        let mut others = self.children(parent).filter(|other| Some(other.id) != renamed);
        match others.find(|other| other.name.to_lowercase() == lower_name) {
            Some(other) => Err(Refusal::Taken(other.name.clone())),
            None => Ok(name),
        }
    }
}

/// What a collection is called whose name was lost.
fn nameless() -> &'static str {
    t!("collection.nameless")
}

fn cleaned_name(raw: &str) -> Changed<String> {
    let printable: String = raw.chars().filter(|letter| !letter.is_control()).collect();
    let name = printable.trim();
    match name.chars().count() {
        0 => Err(Refusal::NoName),
        count if count > MOST_CHARS => Err(Refusal::TooLong),
        _ => Ok(name.to_owned()),
    }
}
