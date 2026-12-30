//! What add-ons put on the library page. Each part asks [`ui_view::Places`] in the frame that draws
//! it, never waits for an answer, and leaves no pixel where nobody adds anything.
//!
//! - `walls`: how each game's clips are grouped, by which add-on, and when a new answer may move
//!   the wall.
//! - [`mod@heading`]: the line over a group, one form for every game.
//! - `cards`: what stands on a clip's card.
//! - `rail`: the list at the wall's left; `scope` the clips a line of it shows alone, their head
//!   over the wall, and the lines as a list of the filter.
//! - `views`: a picked game's heads over the wall and a group's own heading.
//! - `tools`: how the picked game is grouped, and the add-ons' buttons over the wall.
//! - `menu`: the entries in the clip menu and in the menu of a day or a group.
//! - `keys`: the keys of the entries in a clip's menu, while it is closed.
//! - `buttons`: those over the wall and in the bar of a selection, and a group of them.
//!
//! The groups' order is `crate::logic::groups`, their places `super::layout`.

pub(super) mod buttons;
pub(super) mod cards;
pub(super) mod heading;
pub(super) mod keys;
pub(super) mod menu;
pub(super) mod rail;
pub(super) mod scope;
pub(super) mod tools;
pub(super) mod views;
pub(super) mod walls;

pub use self::walls::Choices;

/// What the page keeps of the add-ons between frames.
#[derive(Default)]
pub(crate) struct State {
    pub walls: walls::Walls,
    pub cards: cards::Cards,
    /// What the add-ons' lists beside the wall say, and what a line of them shows on it.
    pub lists: scope::Lists,
    /// The user closed the rail; the app keeps it.
    pub is_rail_closed: bool,
    /// Somebody stands in the rail or in the whole page as in an area (`super::areas`), or has the
    /// page their own way, in this frame.
    pub is_rail_taken: bool,
    pub is_replaced: bool,
    /// The height the heads over the wall took when they were drawn last.
    pub heads: f32,
}

impl State {
    /// Whether an add-on puts something into the rail.
    pub fn has_rail(&self) -> bool {
        !self.lists.read.is_empty() || self.is_rail_taken
    }
}
