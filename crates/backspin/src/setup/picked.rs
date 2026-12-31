//! What a handler takes of the clips it was picked for, and the wall as a view and a handler see it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use backspin_contract::clip::Clip;
use backspin_contract::op::{Answer, Question};
use backspin_contract::place::{Subject, Wall, WallFilter};

use crate::run;

/// So many clips are asked for at a time: more than a window shows, and few enough for a frame.
const PAGE: usize = 64;

/// What the handler of a menu entry on clips can take: one [`Clip`], then the entry is only
/// there for one, or a `Vec<Clip>` for a selection of any size. A wall tool can take [`OnWall`].
pub trait Picked: 'static {
    #[doc(hidden)]
    const IS_ONE: bool;
    #[doc(hidden)]
    fn picked(subject: Subject) -> Option<Self>
    where
        Self: Sized;
}

/// What the wall shows: how the user narrowed it, how many clips that leaves, and the clips by
/// their places, the newest first. A place stays that of its clip as long as the add-on sees this
/// wall, also when a clip is deleted meanwhile. Only the clips that are asked for are read, so a
/// list of thousands costs what is in view:
///
/// ```ignore
/// app.replace(area::LIBRARY_CLIPS, "Table", Self::table);
///
/// fn table(&self, wall: &OnWall) -> View {
///     list(wall.count, 32.0, |at| wall.clip(at).map(|clip| self.line(&clip)))
/// }
/// ```
#[derive(Clone, Debug, Default)]
pub struct OnWall {
    pub filter: WallFilter,
    /// How many clips it shows.
    pub count: usize,
    /// How many there are without the filter and the search.
    pub all: usize,
    wall: u64,
    /// The pages that were read, by their numbers.
    pages: RefCell<BTreeMap<usize, Vec<Option<Rc<Clip>>>>>,
}

impl OnWall {
    pub(crate) fn new(own: Wall) -> Self {
        let Wall { id: wall, filter, count, all } = own;
        let (count, all) = (count as usize, all as usize);
        Self { filter, count, all, wall, pages: RefCell::default() }
    }

    /// The clip at a place of the wall; nothing past its end, and none where it is gone meanwhile.
    pub fn clip(&self, at: usize) -> Option<Rc<Clip>> {
        let page = at / PAGE;
        let mut pages = self.pages.borrow_mut();
        let clips = pages.entry(page).or_insert_with(|| {
            let first = page * PAGE;
            self.at(first..first + PAGE).into_iter().map(|clip| clip.map(Rc::new)).collect()
        });
        clips.get(at % PAGE).cloned().flatten()
    }

    /// The clips of these places, `0..wall.count` for all of them, without those that are gone
    /// meanwhile.
    pub fn clips(&self, places: Range<usize>) -> Vec<Clip> {
        self.at(places).into_iter().flatten().collect()
    }

    /// What is at each of these places.
    fn at(&self, places: Range<usize>) -> Vec<Option<Clip>> {
        let places = places.start..places.end.min(self.count);
        let number = |own: usize| u32::try_from(own).unwrap_or(u32::MAX);
        let (first, count) = (number(places.start), number(places.len()));
        if count == 0 {
            return Vec::new();
        }
        match run::ask(Question::OnWall { wall: self.wall, first, count }) {
            Answer::OnWall(clips) => clips,
            _ => Vec::new(),
        }
    }
}

/// The clips of what something was picked for.
fn clips_of(subject: Subject) -> Vec<Clip> {
    match subject {
        Subject::Clips(clips) | Subject::Library { clips, .. } => clips,
        Subject::Wall(wall) => {
            let wall = OnWall::new(wall);
            wall.clips(0..wall.count)
        }
        Subject::Clip(clip) => vec![*clip],
        _ => Vec::new(),
    }
}

impl Picked for OnWall {
    const IS_ONE: bool = false;
    fn picked(subject: Subject) -> Option<Self> {
        match subject {
            Subject::Wall(wall) => Some(Self::new(wall)),
            _ => None,
        }
    }
}

impl Picked for Clip {
    const IS_ONE: bool = true;
    fn picked(subject: Subject) -> Option<Self> {
        clips_of(subject).into_iter().next()
    }
}

impl Picked for Vec<Clip> {
    const IS_ONE: bool = false;
    fn picked(subject: Subject) -> Option<Self> {
        Some(clips_of(subject))
    }
}
