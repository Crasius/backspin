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

use crate::rules::{Rules, once};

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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl FromStr for Id {
    type Err = std::num::ParseIntError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        u128::from_str_radix(text, 16).map(Self)
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(de::Error::custom)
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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone => f.write_str(t!("collection.unknown")),
            Self::NoName => f.write_str(t!("collection.empty")),
            Self::TooLong => f.write_str(&t!("collection.long", most = MOST_CHARS)),
            Self::Taken(name) => f.write_str(&t!("collection.taken", name)),
            Self::IntoItself => f.write_str(t!("collection.cycle")),
        }
    }
}

impl std::error::Error for Refusal {}

type Changed<T = ()> = Result<T, Refusal>;

/// All collections. See the module.
#[data]
#[serde(from = "Read")]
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
struct Read {
    collections: Vec<Collection>,
}

impl From<Read> for Tree {
    fn from(read: Read) -> Self {
        let mut tree = Self::default();
        tree.join(read.collections);
        tree
    }
}

impl Tree {
    pub fn get(&self, id: Id) -> Option<&Collection> {
        self.collections.iter().find(|own| own.id == id)
    }

    fn get_mut(&mut self, id: Id) -> Changed<&mut Collection> {
        self.collections.iter_mut().find(|own| own.id == id).ok_or(Refusal::Gone)
    }

    /// The collections in `parent`, or those at the top.
    pub fn children(&self, parent: Option<Id>) -> impl Iterator<Item = &Collection> {
        self.collections.iter().filter(move |own| own.parent == parent)
    }

    /// `id` and what it is in, the nearest first.
    pub fn up_from(&self, id: Id) -> impl Iterator<Item = &Collection> {
        let mut next = Some(id);
        let up = std::iter::from_fn(move || {
            let own = self.get(next?)?;
            next = own.parent;
            Some(own)
        });
        up.take(self.collections.len())
    }

    /// `Finals / Aces`
    pub fn path(&self, id: Id) -> String {
        let mut names: Vec<&str> = self.up_from(id).map(|own| own.name.as_str()).collect();
        names.reverse();
        names.join(" / ")
    }

    /// Everything inside `id`, at any depth.
    pub fn below(&self, id: Id) -> Vec<&Collection> {
        let mut found: Vec<&Collection> = self.children(Some(id)).collect();
        let mut at = 0;
        while let Some(own) = found.get(at) {
            found.extend(self.children(Some(own.id)));
            at += 1;
        }
        found
    }

    /// Those used last first, then the others by their names.
    pub fn by_use(&self) -> Vec<&Collection> {
        let mut all: Vec<&Collection> = self.collections.iter().collect();
        all.sort_by_cached_key(|own| {
            let path = self.path(own.id).to_lowercase();
            (std::cmp::Reverse(own.used), own.name.to_lowercase(), path)
        });
        all
    }

    pub fn create(&mut self, parent: Option<Id>, name: &str) -> Changed<Id> {
        if parent.is_some_and(|parent| self.get(parent).is_none()) {
            return Err(Refusal::Gone);
        }
        let name = self.free(name, parent, None)?;
        let (id, rules, used) = (Id::new(), None, None);
        self.collections.push(Collection { id, name, parent, rules, used });
        Ok(id)
    }

    /// [`Tree::create`] with a number behind the name when it is taken.
    pub fn create_numbered(&mut self, parent: Option<Id>, name: &str) -> Changed<Id> {
        let mut tried = name.to_owned();
        let mut number = 1;
        loop {
            match self.create(parent, &tried) {
                Err(Refusal::Taken(_)) if number <= self.collections.len() => {
                    number += 1;
                    tried = format!("{name} {number}");
                }
                done => return done,
            }
        }
    }

    pub fn rename(&mut self, id: Id, name: &str) -> Changed {
        let parent = self.get(id).ok_or(Refusal::Gone)?.parent;
        let name = self.free(name, parent, Some(id))?;
        self.get_mut(id)?.name = name;
        Ok(())
    }

    /// Puts `id` onto, before or after `target`.
    pub fn put(&mut self, id: Id, spot: Spot, target: Id) -> Changed {
        if spot == Spot::On {
            return self.move_to(id, Some(target), usize::MAX);
        }
        let parent = self.get(target).ok_or(Refusal::Gone)?.parent;
        let at = self.children(parent).filter(|own| own.id != id).position(|own| own.id == target);
        self.move_to(id, parent, at.unwrap_or(0) + usize::from(spot == Spot::After))
    }

    /// Puts `id` into `parent` at `place` among those there without itself; a place past the last
    /// puts it last.
    fn move_to(&mut self, id: Id, parent: Option<Id>, place: usize) -> Changed {
        let own = self.get(id).ok_or(Refusal::Gone)?;
        if let Some(parent) = parent {
            self.get(parent).ok_or(Refusal::Gone)?;
            if self.up_from(parent).any(|above| above.id == id) {
                return Err(Refusal::IntoItself);
            }
        }
        self.free(&own.name, parent, Some(id))?;
        let from = self.collections.iter().position(|own| own.id == id).ok_or(Refusal::Gone)?;
        let mut own = self.collections.remove(from);
        own.parent = parent;
        let before = self.children(parent).nth(place).map(|next| next.id);
        let to = before.and_then(|next| self.collections.iter().position(|own| own.id == next));
        self.collections.insert(to.unwrap_or(self.collections.len()), own);
        Ok(())
    }

    /// Takes out `id` and everything in it. No clip is touched.
    pub fn delete(&mut self, id: Id) -> Changed<HashSet<Id>> {
        self.get(id).ok_or(Refusal::Gone)?;
        let gone: HashSet<Id> = self.below(id).iter().map(|own| own.id).chain([id]).collect();
        self.collections.retain(|own| !gone.contains(&own.id));
        Ok(gone)
    }

    /// Rules that narrow nothing would show every clip, so they are none.
    pub fn set_rules(&mut self, id: Id, rules: Rules) -> Changed {
        self.get_mut(id)?.rules = Some(rules.cleaned()).filter(|own| !own.is_empty());
        Ok(())
    }

    pub fn mark_used(&mut self, id: Id, at: Time) -> Changed {
        self.get_mut(id)?.used = Some(at);
        Ok(())
    }

    /// Where a typed name would make a new one, and its name: `Raw` for `For video / Raw` goes into
    /// `For video` when that is there. `None` for nothing, and for a name that is there already,
    /// anywhere when it was typed without a path.
    pub fn wanted(&self, typed: &str) -> Option<(Option<Id>, String)> {
        let typed = typed.trim();
        let inside = typed.rsplit_once('/').and_then(|(path, name)| {
            let path = path.trim().to_lowercase();
            let mut all = self.collections.iter();
            let parent = all.find(|own| self.path(own.id).to_lowercase() == path)?;
            Some((parent.id, name.trim()))
        });
        let name = inside.map_or(typed, |(_, name)| name);
        let lower = name.to_lowercase();
        let is_same = |own: &Collection| own.name.to_lowercase() == lower;
        let is_taken = match inside {
            Some((parent, _)) => self.children(Some(parent)).any(is_same),
            None => self.collections.iter().any(is_same),
        };
        let parent = inside.map(|(parent, _)| parent);
        (!name.is_empty() && !is_taken).then(|| (parent, name.to_owned()))
    }

    /// `own` without the ids no collection has any more, each once.
    pub fn known(&self, own: &[Id]) -> Vec<Id> {
        let mut known: Vec<Id> = own.iter().copied().filter(|id| self.get(*id).is_some()).collect();
        once(&mut known);
        known
    }

    /// Takes in collections from elsewhere, in their order, behind the ones that are here.
    fn join(&mut self, others: Vec<Collection>) {
        let mut seen = HashSet::new();
        let mut waiting: Vec<_> = others.into_iter().filter(|own| seen.insert(own.id)).collect();
        loop {
            let before = waiting.len();
            let (ready, rest): (Vec<_>, Vec<_>) = waiting
                .into_iter()
                .partition(|own| own.parent.is_none_or(|parent| self.get(parent).is_some()));
            for own in ready {
                self.join_one(own);
            }
            waiting = rest;
            // What is left has a parent that is lost or in a circle.
            if waiting.len() == before {
                break;
            }
        }
        for own in waiting {
            self.join_one(Collection { parent: None, ..own });
        }
    }

    fn join_one(&mut self, own: Collection) {
        let whole = clean(&own.name).unwrap_or_else(|_| in_english(nameless).to_owned());
        let mut name = whole.clone();
        let mut number = 2;
        while matches!(self.free(&name, own.parent, None), Err(Refusal::Taken(_))) {
            let end = format!(" ({number})");
            let start: String = whole.chars().take(MOST_CHARS - end.len()).collect();
            name = format!("{}{end}", start.trim_end());
            number += 1;
        }
        let rules = own.rules.map(Rules::cleaned).filter(|own| !own.is_empty());
        self.collections.push(Collection { name, rules, ..own });
    }

    /// `raw` as a name no other one in `parent` has.
    fn free(&self, raw: &str, parent: Option<Id>, own: Option<Id>) -> Changed<String> {
        let name = clean(raw)?;
        let lower = name.to_lowercase();
        let mut others = self.children(parent).filter(|other| Some(other.id) != own);
        match others.find(|other| other.name.to_lowercase() == lower) {
            Some(other) => Err(Refusal::Taken(other.name.clone())),
            None => Ok(name),
        }
    }
}

fn nameless() -> &'static str {
    t!("collection.nameless")
}

fn clean(raw: &str) -> Changed<String> {
    let kept: String = raw.chars().filter(|own| !own.is_control()).collect();
    let name = kept.trim();
    match name.chars().count() {
        0 => Err(Refusal::NoName),
        count if count > MOST_CHARS => Err(Refusal::TooLong),
        _ => Ok(name.to_owned()),
    }
}
