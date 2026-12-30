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

use crate::rules::Rules;
use crate::tree::{Id, Tree};
use crate::{Organise, collections_of};

/// See the module.
pub struct Index {
    /// The clips of each collection with those of the ones in it, and without them.
    with_inside: HashMap<Id, Vec<ClipId>>,
    alone: HashMap<Id, Vec<ClipId>>,
    count_by_hand: HashMap<Id, usize>,
    /// The kinds of moments and the words of what a game said of its sessions.
    pub words: Described,
    /// Ids and names, the most used first.
    pub games: Vec<(String, String)>,
    /// The most used first, then by name.
    pub tags: Vec<String>,
}

impl Index {
    pub fn new(tree: &Tree, clips: &[Clip], words: Described, now: Time) -> Self {
        let filed: Vec<Vec<Id>> = clips.iter().map(collections_of).collect();
        let mut count_by_hand: HashMap<Id, usize> = HashMap::new();
        for id in filed.iter().flatten() {
            *count_by_hand.entry(*id).or_default() += 1;
        }
        let [with_inside, alone] = clips_by_collection(tree, clips, &filed, now);
        Self {
            with_inside,
            alone,
            count_by_hand,
            words,
            games: games_by_use(clips),
            tags: tags_by_use(clips),
        }
    }

    /// The clips `id` shows, the newest first.
    pub fn clips(&self, id: Id, with_inside: bool) -> &[ClipId] {
        let clips = if with_inside { &self.with_inside } else { &self.alone };
        clips.get(&id).map_or(&[], Vec::as_slice)
    }

    /// How many clips are in `id` and the collections in it.
    pub fn clip_count(&self, id: Id) -> usize {
        self.clips(id, true).len()
    }

    /// How many clips the user put into `id`.
    pub fn count_by_hand(&self, id: Id) -> usize {
        self.count_by_hand.get(&id).copied().unwrap_or(0)
    }

    pub fn moment_kind(&self, id: &str) -> Option<&MomentKind> {
        self.words.kinds.iter().find(|kind| kind.id == id)
    }

    /// The kinds a rule can ask for: a streak only counts others.
    pub fn kinds_for_rules(&self) -> impl Iterator<Item = &MomentKind> {
        self.words.kinds.iter().filter(|kind| !kind.is_sum)
    }

    /// The words of what a game said of a session.
    pub fn session_words<'index>(&'index self, name: &str, value: &'index str) -> &'index str {
        let mut session = self.words.session.iter();
        let described = session.find(|fact| fact.name == name && fact.value == value);
        described.map_or(value, |fact| &fact.words)
    }

    /// The most used tags that are not among `held`.
    pub fn tags_besides<'index>(
        &'index self,
        held: &'index [String],
    ) -> impl Iterator<Item = &'index String> {
        self.tags.iter().filter(move |tag| !held.contains(tag))
    }
}

/// The clips of every collection: with those of the ones in it, and without. `filed` says for each
/// clip where the user put it.
fn clips_by_collection(
    tree: &Tree,
    clips: &[Clip],
    filed: &[Vec<Id>],
    now: Time,
) -> [HashMap<Id, Vec<ClipId>>; 2] {
    // The pass works with places in this list; the ids come back at its end.
    let collections = &tree.collections;
    let places: HashMap<Id, usize> =
        collections.iter().enumerate().map(|(place, collection)| (collection.id, place)).collect();
    let place_of = |id: &Id| places.get(id).copied();
    let parents: Vec<Option<usize>> = collections
        .iter()
        .map(|collection| collection.parent.as_ref().and_then(place_of))
        .collect();
    let rules_by_place: Vec<(usize, &Rules)> = collections
        .iter()
        .enumerate()
        .filter_map(|(place, collection)| Some((place, collection.rules.as_ref()?)))
        .collect();

    let mut with_inside: Vec<Vec<ClipId>> = vec![Vec::new(); collections.len()];
    let mut alone = with_inside.clone();
    for (clip, filed_in) in clips.iter().zip(filed) {
        let by_hand = filed_in.iter().filter_map(place_of);
        let fitting = rules_by_place.iter().filter(|(_, rules)| rules.fits(clip, now));
        let by_rule = fitting.map(|(place, _)| *place);
        for start in by_hand.chain(by_rule) {
            push_if_new(&mut alone[start], clip.id);
            let mut next = Some(start);
            while let Some(place) = next {
                // Where it came before, it also went on from.
                if !push_if_new(&mut with_inside[place], clip.id) {
                    break;
                }
                next = parents[place];
            }
        }
    }
    let by_id = |clips_by_place: Vec<Vec<ClipId>>| {
        collections.iter().map(|collection| collection.id).zip(clips_by_place).collect()
    };
    [by_id(with_inside), by_id(alone)]
}

/// Whether `clip`, the one the pass is at, is new there.
fn push_if_new(clips: &mut Vec<ClipId>, clip: ClipId) -> bool {
    let is_new = clips.last() != Some(&clip);
    if is_new {
        clips.push(clip);
    }
    is_new
}

/// The games under the name of each one's newest clip.
fn games_by_use(clips: &[Clip]) -> Vec<(String, String)> {
    let mut names_and_counts: HashMap<&str, (&str, usize)> = HashMap::new();
    for clip in clips {
        let (_, count) = names_and_counts.entry(&clip.game).or_insert((&clip.game_name, 0));
        *count += 1;
    }
    let mut games: Vec<_> = names_and_counts.into_iter().collect();
    games.sort_by_cached_key(|(_, (name, count))| (Reverse(*count), name.to_lowercase(), *name));
    games.into_iter().map(|(id, (name, _))| (id.to_owned(), name.to_owned())).collect()
}

fn tags_by_use(clips: &[Clip]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for clip in clips {
        for (place, tag) in clip.tags.iter().enumerate() {
            let is_repeated = clip.tags[..place].contains(tag);
            if !is_repeated {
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
            let clips = clips::every();
            let words = clips::described();
            self.shelf.read(|shelf| Index::new(&shelf.tree, &clips, words, app::now()))
        })
    }
}
