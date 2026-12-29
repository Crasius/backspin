//! What every collection shows, found in one pass over the library: a clip goes to each collection
//! it is filed in or whose rules it fits, and from there up to those around it. So the work is the
//! clips times the rules, never the clips times all collections.

use std::collections::HashMap;

use backspin::prelude::*;

use crate::tree::{Id, Tree};
use crate::{Collection, Organise, filed};

#[derive(Default)]
struct Own {
    clips: Vec<ClipId>,
    by_hand: usize,
}

/// See the module. The clips are the newest first, as the library gives them.
pub struct Shown(HashMap<Id, Own>);

impl Shown {
    pub fn new(tree: &Tree, clips: &[Clip], now: Time) -> Self {
        let places: HashMap<Id, usize> =
            tree.collections.iter().enumerate().map(|(at, own)| (own.id, at)).collect();
        let place = |id: Id| places.get(&id).copied();
        let around: Vec<Option<usize>> =
            tree.collections.iter().map(|own| own.parent.and_then(place)).collect();
        let ruled = |own: &(usize, &Collection)| own.1.rules.is_some();
        let ruled: Vec<_> = tree.collections.iter().enumerate().filter(ruled).collect();

        let mut shown: Vec<Own> = tree.collections.iter().map(|_| Own::default()).collect();
        for clip in clips {
            let fits = |(_, own): &&(usize, &Collection)| {
                own.rules.as_ref().is_some_and(|rules| rules.fits(clip, now))
            };
            let matched: Vec<usize> = ruled.iter().filter(fits).map(|(at, _)| *at).collect();
            let hand: Vec<usize> = filed(clip).into_iter().filter_map(place).collect();
            for at in hand.iter().filter(|at| !matched.contains(at)) {
                shown[*at].by_hand += 1;
            }
            for &start in matched.iter().chain(&hand) {
                let mut up = std::iter::successors(Some(start), |at| around[*at]);
                let takes = |at: &usize| *at == start || !tree.collections[*at].only_own;
                // Where it came before, it also went on from.
                while let Some(at) = up.by_ref().find(takes)
                    && shown[at].clips.last() != Some(&clip.id)
                {
                    shown[at].clips.push(clip.id);
                }
            }
        }
        Self(tree.collections.iter().map(|own| own.id).zip(shown).collect())
    }

    pub fn clips(&self, id: Id) -> &[ClipId] {
        self.0.get(&id).map_or(&[], |own| &own.clips)
    }

    /// How many clips are in `id` itself only because the user put them there.
    pub fn by_hand(&self, id: Id) -> usize {
        self.0.get(&id).map_or(0, |own| own.by_hand)
    }
}

impl Organise {
    pub(crate) fn shown(&self) -> Shown {
        let clips = clips::find().all();
        self.shelf.read(|shelf| Shown::new(&shelf.tree, &clips, app::now()))
    }
}
