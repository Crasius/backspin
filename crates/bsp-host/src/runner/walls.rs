//! The wall of the library as add-ons know it ([`Wall`]). The app says once which clips it shows
//! and how it is narrowed. An add-on is told the filter and the numbers, and asks for the clips by
//! their places while it draws a list of them, so a filter over thousands costs what is in view.
//!
//! What an add-on was told and what it asks for stay one thing ([`Told`]): the wall may show
//! something else before it asks, and a button does what it does with the clips that were there
//! when the user pressed it. At most two walls are kept for an add-on, each the ids of its clips.

use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::link::{About, ShownWall};
use backspin_contract::place;

use crate::library::Clips;

/// What the wall shows, under a number no other has.
#[derive(Debug, Default)]
pub(crate) struct Wall {
    pub(crate) id: u64,
    pub(crate) shown: ShownWall,
}

impl Wall {
    /// As the add-on `addon` hears of it.
    pub(crate) fn told_to(&self, addon: &str) -> place::Wall {
        let number = |own: usize| u32::try_from(own).unwrap_or(u32::MAX);
        let ShownWall { filter, shown_by, clips, all } = &self.shown;
        let mut filter = filter.clone();
        if shown_by.as_deref() != Some(addon) {
            filter.shown = None;
        }
        place::Wall { id: self.id, filter, count: number(clips.len()), all: *all }
    }

    /// Its clips by their places, with none where one is gone: a place stays that clip's.
    pub(crate) fn clips(&self, clips: &Clips, first: u32, count: u32) -> Vec<Option<Clip>> {
        let ids = self.part(first, count).iter();
        ids.map(|id| clips.get(*id).map(|held| held.clip.clone())).collect()
    }

    /// Which clips stand at these places.
    pub(crate) fn part(&self, first: u32, count: u32) -> &[ClipId] {
        let own = self.shown.clips.get(first as usize..).unwrap_or_default();
        own.get(..count as usize).unwrap_or(own)
    }
}

/// The walls an add-on can ask for clips of: the one its views are about, and the one it last ran
/// for.
#[derive(Default)]
pub(crate) struct Told(Mutex<[Option<Arc<Wall>>; 2]>);

/// What an add-on is told of a wall for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum For {
    View,
    Run,
}

impl Told {
    pub(crate) fn hears(&self, about: &About, wall: &Arc<Wall>, why: For) {
        if matches!(about, About::Wall) {
            let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let [view, run] = &mut *own;
            *match why {
                For::View => view,
                For::Run => run,
            } = Some(Arc::clone(wall));
        }
    }

    /// The wall `id`, if the add-on was told of it.
    pub(crate) fn wall(&self, id: u64) -> Option<Arc<Wall>> {
        let own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.iter().flatten().find(|own| own.id == id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use backspin_contract::place::WallFilter;

    use super::*;
    use crate::library::Held;

    fn wall(id: u64, clips: &[u128]) -> Arc<Wall> {
        let clips = clips.iter().copied().map(ClipId).collect();
        let filter = WallFilter { shown: Some("aces".to_owned()), ..WallFilter::default() };
        let shown_by = Some("organise".to_owned());
        Arc::new(Wall { id, shown: ShownWall { filter, shown_by, clips, all: 9 } })
    }

    fn library(clips: &[u128]) -> Clips {
        let held = |id: &u128| {
            let clip = Clip { id: ClipId(*id), ..Clip::default() };
            let described = Arc::default();
            let video = PathBuf::new();
            Arc::new(Held { clip, video, has_input: false, described, version: 1 })
        };
        Clips::new(clips.iter().map(held).collect())
    }

    #[test]
    fn a_list_of_the_wall_reads_what_is_in_view_and_a_clip_that_is_gone_leaves_its_place() {
        let (wall, clips) = (wall(1, &[5, 3, 8, 2]), library(&[2, 3, 5]));
        let read = |first, count| -> Vec<Option<u128>> {
            let all = wall.clips(&clips, first, count).into_iter();
            all.map(|clip| clip.map(|clip| clip.id.0)).collect()
        };
        assert_eq!(read(0, 2), [Some(5), Some(3)]);
        assert_eq!(read(1, 10), [Some(3), None, Some(2)]);
        assert_eq!(read(3, 1), [Some(2)]);
        assert_eq!(read(4, 10), [None; 0]);
        assert_eq!(wall.told_to("organise").count, 4);
    }

    #[test]
    fn the_key_of_an_add_ons_own_list_is_told_to_nobody_else() {
        let wall = wall(1, &[1]);
        assert_eq!(wall.told_to("organise").filter.shown.as_deref(), Some("aces"));
        assert_eq!(wall.told_to("matches").filter.shown, None);
    }

    /// The user presses a button and types on: what the button does is about the wall they saw.
    #[test]
    fn what_was_picked_on_a_wall_stays_that_wall_while_it_shows_something_else() {
        let told = Told::default();
        told.hears(&About::Wall, &wall(1, &[1]), For::View);
        told.hears(&About::Wall, &wall(1, &[1]), For::Run);
        told.hears(&About::Wall, &wall(2, &[2]), For::View);
        told.hears(&About::None, &wall(3, &[3]), For::Run);
        let there = [1, 2, 3].map(|id| told.wall(id).is_some());
        assert_eq!(there, [true, true, false]);
        told.hears(&About::Wall, &wall(4, &[]), For::Run);
        assert!(told.wall(1).is_none(), "two at most");
    }
}
