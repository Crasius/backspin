//! The user's collections: one flat list in which each names its parent, siblings in their order.
//!
//! - **A name** is trimmed, has 1 to [`MOST_CHARS`] characters, and no sibling has it in any case.
//! - **Every change is checked** and refused with its reason ([`Refusal`]); a refused change
//!   leaves the tree as it was.
//! - **What was read** may hold anything, an earlier Backspin wrote it: [`Tree::join`] gives a lost
//!   or circular parent's children to the top and a taken name a number.

use std::collections::HashSet;
use std::fmt;
use std::hash::BuildHasher;
use std::str::FromStr;

use backspin::prelude::*;
use backspin::serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::rules::Rules;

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
    #[serde(default)]
    pub parent: Option<Id>,
    /// Shows what these match, beside the clips put into it by hand.
    #[serde(default, rename = "filter")]
    pub rules: Option<Rules>,
    /// When the user last put clips into it by hand.
    #[serde(default)]
    pub used: Option<Time>,
    /// Leaves out the clips of the collections in it.
    #[serde(default)]
    pub only_own: bool,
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
            Self::Gone => f.write_str(t!("refused.gone")),
            Self::NoName => f.write_str(t!("refused.no_name")),
            Self::TooLong => f.write_str(&t!("refused.too_long", most = MOST_CHARS)),
            Self::Taken(name) => f.write_str(&t!("refused.taken", name)),
            Self::IntoItself => f.write_str(t!("refused.into_itself")),
        }
    }
}

impl std::error::Error for Refusal {}

type Changed<T = ()> = Result<T, Refusal>;

/// What a typed name means ([`Tree::wanted`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    Have(Id),
    New { parent: Option<Id>, name: String },
}

/// All collections. See the module.
#[data]
#[derive(Default)]
#[serde(from = "Read")]
pub struct Tree {
    pub collections: Vec<Collection>,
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
            (std::cmp::Reverse(own.used), self.path(own.id).to_lowercase())
        });
        all
    }

    pub fn create(&mut self, parent: Option<Id>, name: &str) -> Changed<Id> {
        if parent.is_some_and(|parent| self.get(parent).is_none()) {
            return Err(Refusal::Gone);
        }
        let name = self.free(name, parent, None)?;
        let (id, rules, used, only_own) = (Id::new(), None, None, false);
        self.collections.push(Collection { id, name, parent, rules, used, only_own });
        Ok(id)
    }

    /// [`Tree::create`] with a number behind the name when it is taken.
    pub fn create_numbered(&mut self, parent: Option<Id>, name: &str) -> Changed<Id> {
        let name = self.numbered(name, parent);
        self.create(parent, &name)
    }

    pub fn rename(&mut self, id: Id, name: &str) -> Changed {
        let parent = self.get(id).ok_or(Refusal::Gone)?.parent;
        let name = self.free(name, parent, Some(id))?;
        self.get_mut(id)?.name = name;
        Ok(())
    }

    /// Puts `id` onto, before or after `target`.
    pub fn put(&mut self, id: Id, spot: Spot, target: Id) -> Changed {
        let parent = match spot {
            Spot::On => Some(target),
            Spot::Before | Spot::After => self.get(target).ok_or(Refusal::Gone)?.parent,
        };
        if parent.is_some_and(|parent| self.up_from(parent).any(|own| own.id == id)) {
            return Err(Refusal::IntoItself);
        }
        let own = self.get(id).ok_or(Refusal::Gone)?;
        self.free(&own.name, parent, Some(id))?;
        if id == target {
            return Ok(());
        }
        let place = |all: &[Collection], id| all.iter().position(|own| own.id == id);
        let from = place(&self.collections, id).ok_or(Refusal::Gone)?;
        let mut own = self.collections.remove(from);
        own.parent = parent;
        let at = place(&self.collections, target).ok_or(Refusal::Gone);
        let to = match spot {
            Spot::On => self.collections.len(),
            Spot::Before => at?,
            Spot::After => at? + 1,
        };
        self.collections.insert(to, own);
        Ok(())
    }

    /// Takes out `id` and everything in it. No clip is touched.
    pub fn delete(&mut self, id: Id) -> Changed {
        self.get(id).ok_or(Refusal::Gone)?;
        let gone: HashSet<Id> = self.below(id).iter().map(|own| own.id).chain([id]).collect();
        self.collections.retain(|own| !gone.contains(&own.id));
        Ok(())
    }

    /// Rules that narrow nothing would show every clip, so they are none.
    pub fn set_rules(&mut self, id: Id, rules: Rules) -> Changed {
        self.get_mut(id)?.rules = Some(rules).filter(|own| *own != Rules::default());
        Ok(())
    }

    pub fn set_only_own(&mut self, id: Id, only_own: bool) -> Changed {
        self.get_mut(id)?.only_own = only_own;
        Ok(())
    }

    pub fn mark_used(&mut self, id: Id, at: Time) -> Changed {
        self.get_mut(id)?.used = Some(at);
        Ok(())
    }

    /// Which collection the user means by a name: `aces` the one of that name wherever it is,
    /// `For video / Raw` the one in `For video`. A new one when there is none.
    pub fn wanted(&self, typed: &str) -> Wanted {
        let typed = typed.trim();
        let is_same = |a: &str, b: &str| a.to_lowercase() == b.trim().to_lowercase();
        let find =
            |path: &str| self.collections.iter().find(|own| is_same(&self.path(own.id), path));
        let named = || self.by_use().into_iter().find(|own| is_same(&own.name, typed));
        if let Some(own) = find(typed).or_else(named) {
            return Wanted::Have(own.id);
        }
        if let Some((path, name)) = typed.rsplit_once('/')
            && let Some(parent) = find(path)
        {
            let name = name.trim();
            let mut inside = self.children(Some(parent.id));
            return match inside.find(|own| is_same(&own.name, name)) {
                Some(own) => Wanted::Have(own.id),
                None => Wanted::New { parent: Some(parent.id), name: name.to_owned() },
            };
        }
        Wanted::New { parent: None, name: typed.to_owned() }
    }

    /// Takes in collections from elsewhere, in their order, behind the ones that are here.
    fn join(&mut self, others: Vec<Collection>) {
        let mut waiting = others;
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
        if self.get(own.id).is_none() {
            let name = clean(&own.name).unwrap_or_else(|_| t!("collection.nameless").to_owned());
            let name = self.numbered(&name, own.parent);
            self.collections.push(Collection { name, ..own });
        }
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

    fn numbered(&self, name: &str, parent: Option<Id>) -> String {
        let mut tried = name.to_owned();
        let mut number = 2;
        while matches!(self.free(&tried, parent, None), Err(Refusal::Taken(_))) {
            let end = format!(" {number}");
            let start: String = name.chars().take(MOST_CHARS - end.len()).collect();
            tried = format!("{}{end}", start.trim_end());
            number += 1;
        }
        tried
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn collection(id: u128, name: &str, parent: Option<u128>) -> Collection {
        let (id, name, parent) = (Id(id), name.to_owned(), parent.map(Id));
        Collection { id, name, parent, rules: None, used: None, only_own: false }
    }

    /// Finals [Aces, Clutches], Montage
    fn tree() -> Tree {
        let mut tree = Tree::default();
        tree.join(vec![
            collection(1, "Finals", None),
            collection(2, "Aces", Some(1)),
            collection(3, "Clutches", Some(1)),
            collection(4, "Montage", None),
        ]);
        tree
    }

    fn paths(tree: &Tree) -> Vec<String> {
        fn walk(tree: &Tree, parent: Option<Id>, into: &mut Vec<String>) {
            for own in tree.children(parent) {
                into.push(tree.path(own.id));
                walk(tree, Some(own.id), into);
            }
        }
        let mut all = Vec::new();
        walk(tree, None, &mut all);
        all
    }

    #[test]
    fn a_collection_goes_onto_before_and_after_another() {
        let cases = [
            (4, Spot::On, 1, "Finals|Finals / Aces|Finals / Clutches|Finals / Montage"),
            (4, Spot::Before, 1, "Montage|Finals|Finals / Aces|Finals / Clutches"),
            (4, Spot::Before, 3, "Finals|Finals / Aces|Finals / Montage|Finals / Clutches"),
            (2, Spot::After, 3, "Finals|Finals / Clutches|Finals / Aces|Montage"),
            (2, Spot::After, 1, "Finals|Finals / Clutches|Aces|Montage"),
            (1, Spot::After, 1, "Finals|Finals / Aces|Finals / Clutches|Montage"),
        ];
        for (id, spot, target, after) in cases {
            let mut tree = tree();
            assert_eq!(tree.put(Id(id), spot, Id(target)), Ok(()), "{id} {spot:?} {target}");
            assert_eq!(paths(&tree).join("|"), after, "{id} {spot:?} {target}");
        }
    }

    #[test]
    fn a_change_that_cannot_be_is_refused_and_leaves_the_tree() {
        let mut tree = tree();
        let before = tree.clone();
        assert_eq!(tree.put(Id(1), Spot::On, Id(2)), Err(Refusal::IntoItself));
        assert_eq!(tree.put(Id(1), Spot::Before, Id(2)), Err(Refusal::IntoItself));
        assert_eq!(tree.put(Id(1), Spot::On, Id(1)), Err(Refusal::IntoItself));
        assert_eq!(tree.rename(Id(4), " finals "), Err(Refusal::Taken("Finals".to_owned())));
        assert_eq!(tree.rename(Id(4), " \u{7}"), Err(Refusal::NoName));
        assert_eq!(tree.create(None, &"x".repeat(MOST_CHARS + 1)), Err(Refusal::TooLong));
        assert_eq!(tree.create(Some(Id(9)), "New"), Err(Refusal::Gone));
        assert_eq!(tree, before);
    }

    #[test]
    fn a_typed_name_finds_a_collection_or_says_where_the_new_one_goes() {
        let tree = tree();
        let new = |parent: Option<u128>, name: &str| Wanted::New {
            parent: parent.map(Id),
            name: name.to_owned(),
        };
        let cases = [
            ("aces", Wanted::Have(Id(2))),
            (" finals / ACES ", Wanted::Have(Id(2))),
            ("Finals/Aces", Wanted::Have(Id(2))),
            ("Finals / Funny", new(Some(1), "Funny")),
            ("Funny", new(None, "Funny")),
            ("1/2", new(None, "1/2")),
        ];
        for (typed, wanted) in cases {
            assert_eq!(tree.wanted(typed), wanted, "{typed}");
        }
    }

    #[test]
    fn what_a_damaged_file_holds_joins_by_the_rules() {
        let mut tree = Tree::default();
        tree.join(vec![
            collection(1, "Child", Some(2)),
            collection(2, " Parent ", None),
            collection(2, "Second of an id", None),
            collection(3, "\u{7}", Some(4)),
            collection(4, "parent", Some(3)),
            collection(5, "Lost", Some(99)),
        ]);
        assert_eq!(
            paths(&tree),
            ["Parent", "Parent / Child", "Collection", "parent 2", "Lost"],
            "a circle and a lost parent end at the top"
        );
    }
}
