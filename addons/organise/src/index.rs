//! What every collection shows and what the library has to offer for rules and tags, found in one
//! pass over the clips and kept until a clip, a collection or the day is another ([`Memo`]).
//!
//! A clip goes to each collection it is filed in or whose rules it fits, and from there up to
//! those around it. So the work is the clips times the rules, never the clips times all
//! collections.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use backspin::contract::clip::{Described, MomentKind};
use backspin::prelude::*;

use crate::tree::{Collection, Id, Tree};
use crate::{Organise, filed};

/// See the module.
pub struct Index {
    /// The clips of each collection with those of the ones in it, and without them.
    with_inside: HashMap<Id, Vec<ClipId>>,
    alone: HashMap<Id, Vec<ClipId>>,
    by_hand: HashMap<Id, usize>,
    /// The kinds of moments and the words of what a game said of its sessions.
    pub words: Described,
    /// Ids and names, the most used first.
    pub games: Vec<(String, String)>,
    /// The most used first, then by name.
    pub tags: Vec<String>,
}

impl Index {
    pub fn new(tree: &Tree, clips: &[Clip], words: Described, now: Time) -> Self {
        let mut by_hand: HashMap<Id, usize> = HashMap::new();
        let filed: Vec<Vec<Id>> = clips.iter().map(filed).collect();
        for id in filed.iter().flatten() {
            *by_hand.entry(*id).or_default() += 1;
        }
        let [with_inside, alone] = shown(tree, clips, &filed, now);
        let (games, tags) = (games(clips), tags(clips));
        Self { with_inside, alone, by_hand, words, games, tags }
    }

    /// The clips `id` shows, the newest first.
    pub fn clips(&self, id: Id, with_inside: bool) -> &[ClipId] {
        let own = if with_inside { &self.with_inside } else { &self.alone };
        own.get(&id).map_or(&[], Vec::as_slice)
    }

    /// How many clips the user put into `id`.
    pub fn by_hand(&self, id: Id) -> usize {
        self.by_hand.get(&id).copied().unwrap_or(0)
    }

    pub fn kind(&self, id: &str) -> Option<&MomentKind> {
        self.words.kinds.iter().find(|own| own.id == id)
    }

    /// The kinds a rule can ask for: a streak only counts others.
    pub fn kinds(&self) -> impl Iterator<Item = &MomentKind> {
        self.words.kinds.iter().filter(|own| !own.is_sum)
    }

    /// The words of what a game said of a session.
    pub fn said<'a>(&'a self, name: &str, value: &'a str) -> &'a str {
        let own = self.words.session.iter().find(|own| own.name == name && own.value == value);
        own.map_or(value, |own| &own.words)
    }

    /// The most used tags that `own` does not hold.
    pub fn missing<'a>(&'a self, own: &'a [String]) -> impl Iterator<Item = &'a String> {
        self.tags.iter().filter(move |tag| !own.contains(tag))
    }
}

/// The clips of every collection: with those of the ones in it, and without.
fn shown(
    tree: &Tree,
    clips: &[Clip],
    filed: &[Vec<Id>],
    now: Time,
) -> [HashMap<Id, Vec<ClipId>>; 2] {
    let all = &tree.collections;
    let places: HashMap<Id, usize> = all.iter().enumerate().map(|(at, own)| (own.id, at)).collect();
    let place = |id: &Id| places.get(id).copied();
    let around: Vec<Option<usize>> =
        all.iter().map(|own| own.parent.as_ref().and_then(place)).collect();
    let ruled = |(at, own): (usize, &'_ Collection)| own.rules.clone().map(|rules| (at, rules));
    let ruled: Vec<_> = all.iter().enumerate().filter_map(ruled).collect();

    let mut with_inside: Vec<Vec<ClipId>> = vec![Vec::new(); all.len()];
    let mut alone = with_inside.clone();
    for (clip, filed) in clips.iter().zip(filed) {
        let fits = ruled.iter().filter(|(_, rules)| rules.fits(clip, now)).map(|(at, _)| *at);
        for start in filed.iter().filter_map(place).chain(fits) {
            take(&mut alone, start, clip.id);
            // Where it came before, it also went on from.
            let mut up = Some(start);
            while let Some(at) = up.filter(|at| take(&mut with_inside, *at, clip.id)) {
                up = around[at];
            }
        }
    }
    let ids = || all.iter().map(|own| own.id);
    [ids().zip(with_inside).collect(), ids().zip(alone).collect()]
}

/// Whether `clip`, the one the pass is at, is new there.
fn take(shown: &mut [Vec<ClipId>], at: usize, clip: ClipId) -> bool {
    let own = &mut shown[at];
    let is_new = own.last() != Some(&clip);
    if is_new {
        own.push(clip);
    }
    is_new
}

/// The games under the name of each one's newest clip.
fn games(clips: &[Clip]) -> Vec<(String, String)> {
    let mut found: HashMap<&str, (&str, usize)> = HashMap::new();
    for clip in clips {
        found.entry(&clip.game).or_insert((&clip.game_name, 0)).1 += 1;
    }
    let mut games: Vec<_> = found.into_iter().collect();
    games.sort_by_cached_key(|(_, (name, count))| (Reverse(*count), name.to_lowercase(), *name));
    games.into_iter().map(|(id, (name, _))| (id.to_owned(), name.to_owned())).collect()
}

fn tags(clips: &[Clip]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for clip in clips {
        for (at, tag) in clip.tags.iter().enumerate() {
            if !clip.tags[..at].contains(tag) {
                *counts.entry(tag).or_default() += 1;
            }
        }
    }
    let mut tags: Vec<_> = counts.into_iter().collect();
    // They stand by name, which stays so among those used as often.
    tags.sort_by_key(|(_, count)| Reverse(*count));
    tags.into_iter().map(|(tag, _)| tag.to_owned()).collect()
}

impl Organise {
    pub(crate) fn index(&self) -> Rc<Index> {
        self.index.get(|| {
            let (clips, words) = (clips::find().all(), clips::described());
            self.shelf.read(|shelf| Index::new(&shelf.tree, &clips, words, app::now()))
        })
    }
}
