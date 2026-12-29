//! How a node looks beyond what it is.
//!
//! - [`Paint`] is what nobody around the node feels: colours, an edge, a turn. [`Room`] is what its
//!   neighbours feel: sizes, spaces, whether it is there at all. Both hang on any node.
//! - **The later one wins**, field by field: the theme, the node's own look, then each
//!   [`super::When`] that holds, in the order they stand. Nothing else weighs.
//! - **What the hand does moves nobody**: the room of a `when` that waits for the pointer or the
//!   keyboard is left out, and the pointer finds a node where it stands without what such a `when`
//!   does to it.
//! - What the app itself needs to be seen comes last and cannot be taken away: the ring of the
//!   keyboard, the look of what cannot be used.

use serde::{Deserialize, Serialize};

use super::{Align, Amount, Picture};
use crate::drawing::Color;
use crate::is_default;

/// What changes how a node is painted and nothing around it. What is not said stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paint {
    /// Its ground, one over the other: a picture, and a shade over it. An empty list takes the
    /// ground away that it has by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Vec<Fill>>,
    /// The colour of its words and icons, and of all below it that say none ([`Color::Ink`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ink: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge: Option<Edge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corners: Option<Corners>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shade: Option<Shade>,
    /// From 0 to 1, for it and for each thing in it by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<Amount>,
    /// In degrees, the way a clock runs, around its middle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Amount>,
    /// 1 is its own size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<Amount>,
    /// To the right and down, in points, from where it would stand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift: Option<[Amount; 2]>,
    /// Where it stands in the [`super::Kind::Stack`] it is in, across and down: 0 is at the start,
    /// 1 at the end, 0.5 in the middle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[Amount; 2]>,
    /// What stands over its edges is cut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cuts: Option<bool>,
    /// It is not seen, not read and takes no click, and its place stays. One that something the hand
    /// does would show is reached with Tab all the same, and seen for as long as it has the keyboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
}

/// What changes where things stand. What is not said stays as it is; a length is in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    /// Around its children.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad: Option<Sides>,
    /// Between its children: beside each other, and below each other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<Length>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<Length>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub least_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub least_height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most_height: Option<f32>,
    /// Its width by its height: `16.0 / 9.0`. The side that is not known follows the other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f32>,
    /// Its share of the space left over, as [`super::Look::grow`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grow: Option<f32>,
    /// The way the children of a [`super::Kind::Row`] or a [`super::Kind::Column`] run: a row that
    /// is a column where it is narrow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs: Option<Axis>,
    /// Where its children stand in the direction they run in, where none of them grows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spread: Option<Spread>,
    /// Where it stands itself across the direction it runs in, whatever its parent says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stands: Option<Align>,
    /// The columns of a [`super::Kind::Grid`] or a [`super::Kind::Table`], in place of what these
    /// say themselves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks: Option<Vec<Track>>,
    /// As many equal columns as have at least this width, for a grid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub least_cell: Option<f32>,
    /// The columns of a grid it takes itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<u16>,
    /// How a [`super::Kind::Scroll`] scrolls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scrolls: Option<Scrolls>,
    /// It is not there: no place, no gap. One that eases folds and unfolds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_gone: Option<bool>,
    /// It stays at the top of what scrolls while its part of it passes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sticks: Option<bool>,
    /// In a row without room for all, those with the highest rank go first, whole. Without one it
    /// stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<u16>,
    /// The letters of its words, and of all below it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub letters: Option<Letters>,
}

/// A width or a height.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Length {
    /// In points, or in shares of the room it is given.
    pub to: Amount,
    #[serde(skip_serializing_if = "is_default")]
    pub is_share: bool,
}

impl From<f32> for Length {
    fn from(points: f32) -> Self {
        Self { to: points.into(), is_share: false }
    }
}

/// How wide a column is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Track {
    Points(f32),
    /// Its share of what the others leave, but never less than what stands in it needs.
    Share(f32),
    /// As wide as the widest part in it.
    Fit,
    /// As [`Track::Fit`], but at least and at most so wide.
    Between(f32, f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Across,
    #[default]
    Down,
}

/// How something scrolls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scrolls {
    pub way: Axis,
    /// It comes to rest where a child of what it scrolls begins.
    #[serde(skip_serializing_if = "is_default")]
    pub snaps: bool,
    /// It stays at its end when something is added there, for as long as the user is at the end.
    #[serde(skip_serializing_if = "is_default")]
    pub follows_end: bool,
}

/// How words are set, beyond their [`super::TextStyle`]. What is not said is the style's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Letters {
    /// In points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// 400 is plain, 700 bold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    /// Between two letters, in shares of their size: `-0.02` for a large head.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_slanted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::drawing::Face>,
    /// No more lines than these; the last one ends in an ellipsis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most_lines: Option<u16>,
    /// Where a line stands in its room.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stands: Option<Align>,
    /// The user can mark and copy them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_be_marked: Option<bool>,
}

/// Four sides, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sides {
    #[serde(skip_serializing_if = "is_default")]
    pub top: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub right: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub bottom: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub left: f32,
}

impl Sides {
    pub const fn all(own: f32) -> Self {
        Self { top: own, right: own, bottom: own, left: own }
    }

    pub const fn of(across: f32, down: f32) -> Self {
        Self { top: down, right: across, bottom: down, left: across }
    }
}

/// What a surface is filled with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fill {
    Color(Color),
    /// From one side to the other. At 0 degrees it runs to the right, at 90 down.
    Along {
        angle: f32,
        stops: Vec<Stop>,
    },
    /// From a point outwards; `at` in shares of the surface, `reach` in shares of its larger side.
    Around {
        at: [f32; 2],
        reach: f32,
        stops: Vec<Stop>,
    },
    /// The way a clock runs around a point, from the top: a colour wheel, a ring that fades.
    Turning {
        at: [f32; 2],
        stops: Vec<Stop>,
    },
    Picture {
        picture: Picture,
        #[serde(default, skip_serializing_if = "is_default")]
        fit: Fit,
        /// The point of the picture that stays in view when it is cut, in shares of it; the middle
        /// without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus: Option<[f32; 2]>,
    },
}

impl From<Color> for Fill {
    fn from(own: Color) -> Self {
        Self::Color(own)
    }
}

impl From<super::Tone> for Fill {
    fn from(own: super::Tone) -> Self {
        Self::Color(own.into())
    }
}

/// A colour of a fill that runs, at a share of its way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stop {
    pub at: f32,
    pub color: Color,
}

/// How a picture stands in a room of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    /// It fills the room, and what does not fit is cut.
    #[default]
    Cover,
    /// It is there whole.
    Whole,
    /// It fills the room and loses its shape.
    Stretch,
}

/// The line around a surface, inside it; of an outline in a drawing the line along it, as thick as
/// its top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Edge {
    /// How thick it is at each side.
    pub width: Sides,
    pub color: Color,
}

/// How round the corners are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Corners {
    /// The theme's, for something as large as a tile, a button or a card.
    Tile,
    Control,
    Card,
    /// As round as it can be.
    Round,
    /// In points: top left, top right, bottom right, bottom left.
    Points([f32; 4]),
}

/// How far a surface stands over what is under it. The theme decides how that looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shade {
    #[default]
    Flat,
    Raised,
    Floating,
}

/// The pointer over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Grab,
    Cross,
    Text,
    SizeAcross,
    SizeDown,
    Forbidden,
}

/// Where children stand in the direction they run in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spread {
    #[default]
    Start,
    Center,
    End,
    /// The first at the start, the last at the end, the same space between them.
    Between,
    /// The same space around each.
    Around,
}
