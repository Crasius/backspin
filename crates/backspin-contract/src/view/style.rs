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

use super::{Align, Amount, Picture, Space, Tone};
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
    /// Which point of itself stands there, in shares of itself; the same shares without a word, so
    /// that it stays inside: at 1 its right edge is at the right edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<[f32; 2]>,
    /// What stands over its edges is cut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cuts: Option<bool>,
    /// Only this part of it is seen, in shares of it: from the left and the top to the right and the
    /// foot. Its place stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<[Amount; 4]>,
    /// It is not seen, not read and takes no click, and its place stays. One that something the hand
    /// does would show is reached with Tab all the same, and seen for as long as it has the keyboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
}

impl Paint {
    /// Lays `later` over it: what that says counts, the rest stays.
    pub fn lay(&mut self, later: Self) {
        let Self {
            fill,
            ink,
            edge,
            corners,
            shade,
            opacity,
            turn,
            scale,
            shift,
            at,
            by,
            cuts,
            part,
            is_hidden,
            cursor,
        } = later;
        put(&mut self.fill, fill);
        put(&mut self.ink, ink);
        put(&mut self.edge, edge);
        put(&mut self.corners, corners);
        put(&mut self.shade, shade);
        put(&mut self.opacity, opacity);
        put(&mut self.turn, turn);
        put(&mut self.scale, scale);
        put(&mut self.shift, shift);
        put(&mut self.at, at);
        put(&mut self.by, by);
        put(&mut self.cuts, cuts);
        put(&mut self.part, part);
        put(&mut self.is_hidden, is_hidden);
        put(&mut self.cursor, cursor);
    }
}

/// What changes where things stand. What is not said stays as it is; a length is in points.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    /// Around its children.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad: Option<Pads>,
    /// Between its children: beside each other, and below each other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gap: Option<[Dist; 2]>,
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
    /// Where its children stand across the direction they run in, in place of [`super::Look::align`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    /// The columns of a [`super::Kind::Grid`] or a [`super::Kind::Table`], in place of what these
    /// say themselves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<Column>>,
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

impl Room {
    /// Lays `later` over it: what that says counts, the rest stays.
    pub fn lay(&mut self, later: Self) {
        let Self {
            pad,
            gap,
            width,
            height,
            least_width,
            least_height,
            most_width,
            most_height,
            ratio,
            grow,
            runs,
            spread,
            stands,
            align,
            columns,
            least_cell,
            span,
            scrolls,
            is_gone,
            sticks,
            rank,
            letters,
        } = later;
        put(&mut self.pad, pad);
        put(&mut self.gap, gap);
        put(&mut self.width, width);
        put(&mut self.height, height);
        put(&mut self.least_width, least_width);
        put(&mut self.least_height, least_height);
        put(&mut self.most_width, most_width);
        put(&mut self.most_height, most_height);
        put(&mut self.ratio, ratio);
        put(&mut self.grow, grow);
        put(&mut self.runs, runs);
        put(&mut self.spread, spread);
        put(&mut self.stands, stands);
        put(&mut self.align, align);
        put(&mut self.columns, columns);
        put(&mut self.least_cell, least_cell);
        put(&mut self.span, span);
        put(&mut self.scrolls, scrolls);
        put(&mut self.is_gone, is_gone);
        put(&mut self.sticks, sticks);
        put(&mut self.rank, rank);
        if let Some(letters) = letters {
            self.letters.get_or_insert_default().lay(letters);
        }
    }
}

fn put<T>(own: &mut Option<T>, later: Option<T>) {
    if later.is_some() {
        *own = later;
    }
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

/// How wide a column of a grid or a table is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Column {
    Points(f32),
    /// Its share of what the others leave, but never less than what stands in it needs.
    Share(f32),
    /// As wide as the widest part in it.
    Fit,
    /// As [`Column::Fit`], but at least and at most so wide.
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

impl Letters {
    /// Lays `later` over it: what that says counts, the rest stays.
    pub fn lay(&mut self, later: Self) {
        let Self { size, weight, spacing, is_slanted, face, most_lines, stands, can_be_marked } =
            later;
        put(&mut self.size, size);
        put(&mut self.weight, weight);
        put(&mut self.spacing, spacing);
        put(&mut self.is_slanted, is_slanted);
        put(&mut self.face, face);
        put(&mut self.most_lines, most_lines);
        put(&mut self.stands, stands);
        put(&mut self.can_be_marked, can_be_marked);
    }

    /// So large, in points.
    #[must_use]
    pub const fn size(mut self, points: f32) -> Self {
        self.size = Some(points);
        self
    }

    /// 400 is plain, 700 bold.
    #[must_use]
    pub const fn weight(mut self, own: u16) -> Self {
        self.weight = Some(own);
        self
    }

    /// Between two letters, in shares of their size.
    #[must_use]
    pub const fn spacing(mut self, own: f32) -> Self {
        self.spacing = Some(own);
        self
    }

    #[must_use]
    pub const fn slanted(mut self) -> Self {
        self.is_slanted = Some(true);
        self
    }

    #[must_use]
    pub const fn face(mut self, own: crate::drawing::Face) -> Self {
        self.face = Some(own);
        self
    }

    /// The last of so many lines ends in an ellipsis.
    #[must_use]
    pub const fn most_lines(mut self, own: u16) -> Self {
        self.most_lines = Some(own);
        self
    }

    /// Where a line stands in its room.
    #[must_use]
    pub const fn stands(mut self, own: Align) -> Self {
        self.stands = Some(own);
        self
    }

    /// The user can mark and copy them.
    #[must_use]
    pub const fn markable(mut self) -> Self {
        self.can_be_marked = Some(true);
        self
    }
}

/// A distance: one the theme has a name for, or points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Dist {
    Named(Space),
    Points(f32),
}

impl Default for Dist {
    fn default() -> Self {
        Self::Points(0.0)
    }
}

impl From<Space> for Dist {
    fn from(own: Space) -> Self {
        Self::Named(own)
    }
}

impl From<f32> for Dist {
    fn from(points: f32) -> Self {
        Self::Points(points)
    }
}

/// The space inside each of the four sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pads {
    #[serde(skip_serializing_if = "is_default")]
    pub top: Dist,
    #[serde(skip_serializing_if = "is_default")]
    pub right: Dist,
    #[serde(skip_serializing_if = "is_default")]
    pub bottom: Dist,
    #[serde(skip_serializing_if = "is_default")]
    pub left: Dist,
}

impl<D: Into<Dist>> From<D> for Pads {
    /// The same on all sides.
    fn from(own: D) -> Self {
        let own = own.into();
        Self { top: own, right: own, bottom: own, left: own }
    }
}

impl Scrolls {
    /// Its children stand beside each other and go sideways.
    pub fn across() -> Self {
        Self { way: Axis::Across, ..Self::default() }
    }

    /// Its children stand below each other, as without a word.
    pub fn down() -> Self {
        Self::default()
    }

    /// It comes to rest where a child of it begins.
    #[must_use]
    pub const fn snapping(mut self) -> Self {
        self.snaps = true;
        self
    }

    /// It stays at its end when something is added there, for as long as the user is at the end: a
    /// chat, a log.
    #[must_use]
    pub const fn following(mut self) -> Self {
        self.follows_end = true;
        self
    }
}

impl From<f32> for Letters {
    /// So large, in points, and as they are else.
    fn from(size: f32) -> Self {
        Self { size: Some(size), ..Self::default() }
    }
}

impl Pads {
    /// At the top, the right, the foot and the left.
    pub fn each<D: Into<Dist>>([top, right, bottom, left]: [D; 4]) -> Self {
        Self { top: top.into(), right: right.into(), bottom: bottom.into(), left: left.into() }
    }

    /// Only above.
    pub fn top(own: impl Into<Dist>) -> Self {
        Self { top: own.into(), ..Self::default() }
    }

    /// Only at its foot.
    pub fn bottom(own: impl Into<Dist>) -> Self {
        Self { bottom: own.into(), ..Self::default() }
    }

    /// Only at its left.
    pub fn left(own: impl Into<Dist>) -> Self {
        Self { left: own.into(), ..Self::default() }
    }

    /// Only at its right.
    pub fn right(own: impl Into<Dist>) -> Self {
        Self { right: own.into(), ..Self::default() }
    }

    /// `across` at the left and the right, `down` at the top and the foot.
    pub fn of(across: impl Into<Dist>, down: impl Into<Dist>) -> Self {
        let (across, down) = (across.into(), down.into());
        Self { top: down, right: across, bottom: down, left: across }
    }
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

impl From<f32> for Sides {
    /// The same on all of them.
    fn from(own: f32) -> Self {
        Self { top: own, right: own, bottom: own, left: own }
    }
}

impl Sides {
    pub const fn top(top: f32) -> Self {
        Self { top, right: 0.0, bottom: 0.0, left: 0.0 }
    }

    pub const fn right(right: f32) -> Self {
        Self { top: 0.0, right, bottom: 0.0, left: 0.0 }
    }

    pub const fn bottom(bottom: f32) -> Self {
        Self { top: 0.0, right: 0.0, bottom, left: 0.0 }
    }

    pub const fn left(left: f32) -> Self {
        Self { top: 0.0, right: 0.0, bottom: 0.0, left }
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
    /// One colour, that of these at which a value stands now; between two of them it is mixed.
    Follows {
        at: Amount,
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

impl From<Picture> for Fill {
    /// It fills the surface, and what does not fit is cut.
    fn from(picture: Picture) -> Self {
        Self::Picture { picture, fit: Fit::Cover, focus: None }
    }
}

impl Fill {
    /// From one side to the other: 0 degrees to the right, 90 down. The colours stand as far apart
    /// as each other, `Fill::along(90.0, [Color::Surface, Color::HOVER])`, or each at a share of the
    /// way: `Fill::along(90.0, [(0.0, Color::SCRIM.faded(0.0)), (0.6, Color::SCRIM)])`.
    pub fn along<C: Into<Stop>>(angle: f32, stops: impl IntoIterator<Item = C>) -> Self {
        Self::Along { angle, stops: run(stops) }
    }

    /// From a point outwards: `at` in shares of the surface, `reach` in shares of its larger side.
    pub fn around<C: Into<Stop>>(
        at: [f32; 2],
        reach: f32,
        stops: impl IntoIterator<Item = C>,
    ) -> Self {
        Self::Around { at, reach, stops: run(stops) }
    }

    /// The way a clock runs around a point, from the top.
    pub fn turning<C: Into<Stop>>(at: [f32; 2], stops: impl IntoIterator<Item = C>) -> Self {
        Self::Turning { at, stops: run(stops) }
    }

    /// A picture whose point `focus`, in shares of it, stays in view when it is cut.
    pub const fn picture(picture: Picture, focus: [f32; 2]) -> Self {
        Self::Picture { picture, fit: Fit::Cover, focus: Some(focus) }
    }
}

fn run<C: Into<Stop>>(stops: impl IntoIterator<Item = C>) -> Vec<Stop> {
    let mut stops: Vec<Stop> = stops.into_iter().map(Into::into).collect();
    let last = stops.len().saturating_sub(1).max(1);
    for (at, own) in stops.iter_mut().enumerate().filter(|(_, own)| own.at.is_nan()) {
        #[expect(clippy::cast_precision_loss, reason = "a few colours")]
        let share = at as f32 / last as f32;
        own.at = share;
    }
    stops
}

impl<C: Into<Color>> From<(f32, C)> for Stop {
    fn from((at, color): (f32, C)) -> Self {
        Self { at, color: color.into() }
    }
}

/// Where a colour stands that says nothing about it, until all of them are known ([`run`]).
const BY_ITSELF: f32 = f32::NAN;

impl From<Color> for Stop {
    fn from(color: Color) -> Self {
        Self { at: BY_ITSELF, color }
    }
}

impl From<Tone> for Stop {
    fn from(tone: Tone) -> Self {
        Self { at: BY_ITSELF, color: tone.into() }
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

impl From<f32> for Corners {
    /// All of them, in points.
    fn from(own: f32) -> Self {
        Self::Points([own; 4])
    }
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
