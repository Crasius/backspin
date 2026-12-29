//! What a handler takes of the clips it was picked for.

use backspin_contract::clip::Clip;
use backspin_contract::place::WallFilter;

/// What the handler of a menu entry on clips can take: one [`Clip`], then the entry is only
/// there for one, or a `Vec<Clip>` for a selection of any size. A wall tool can take [`OnWall`].
pub trait Picked: 'static {
    #[doc(hidden)]
    const IS_ONE: bool;
    #[doc(hidden)]
    fn picked(clips: Vec<Clip>, filter: WallFilter) -> Option<Self>
    where
        Self: Sized;
}

/// The clips the wall shows and how the user narrowed it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OnWall {
    pub clips: Vec<Clip>,
    pub filter: WallFilter,
}

impl Picked for OnWall {
    const IS_ONE: bool = false;
    fn picked(clips: Vec<Clip>, filter: WallFilter) -> Option<Self> {
        Some(Self { clips, filter })
    }
}

impl Picked for Clip {
    const IS_ONE: bool = true;
    fn picked(clips: Vec<Clip>, _: WallFilter) -> Option<Self> {
        clips.into_iter().next()
    }
}

impl Picked for Vec<Clip> {
    const IS_ONE: bool = false;
    fn picked(clips: Vec<Clip>, _: WallFilter) -> Option<Self> {
        Some(clips)
    }
}
