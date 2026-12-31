//! How anything looks beyond what it is: colours, edges, sizes, motion.
//!
//! ```ignore
//! column(face)
//!     .fill(Color::Surface)
//!     .corners(Corners::Card)
//!     .when(Hover, |look| look.fill(Color::HOVER).edge(1.0, Tone::Accent))
//!     .when(narrow(520.0), |look| look.pad(Space::Small))
//!     .eases(120)
//! ```
//!
//! - The words of [`Painted`] move nobody: a view, an [`Area`](super::Area) of a drawing and what
//!   `.when(Hover, ..)` hands you have them.
//! - The words of [`Roomed`] change where things stand: a view has them, and what a `when` hands you
//!   that waits for no hand. A card that grew under the pointer would push its neighbour under it,
//!   so `.when(Hover, |look| look.width(..))` does not compile.
//! - **The later line wins.** Nothing else weighs.

use backspin_contract::drawing::Color;
use backspin_contract::view::{
    Align, Amount, Axis, Column, Corners, Cursor, Dist, Edge, Fill, Length, Letters, Pads, Paint,
    Picture, Room, Scrolls, Shade, Sides, Space, Spread, Tone,
};

/// What a surface is filled with, one over the other: a colour, a run of colours, a picture, or a
/// list of them.
#[derive(Clone, Debug, Default)]
pub struct Fills(Vec<Fill>);

macro_rules! fills {
    ($($own:ty)*) => {$(
        impl From<$own> for Fills {
            fn from(own: $own) -> Self {
                Self(vec![own.into()])
            }
        }
    )*};
}

fills!(Color Tone Picture Fill);

impl<F: Into<Fill>> From<Vec<F>> for Fills {
    fn from(own: Vec<F>) -> Self {
        Self(own.into_iter().map(Into::into).collect())
    }
}

impl<F: Into<Fill>, const N: usize> From<[F; N]> for Fills {
    fn from(own: [F; N]) -> Self {
        Self(own.into_iter().map(Into::into).collect())
    }
}

/// What changes how something is painted and nothing around it.
pub trait Painted: Sized {
    #[doc(hidden)]
    fn paint_mut(&mut self) -> &mut Paint;

    /// Its ground: `.fill(Tone::Accent)`, `.fill(Color::Surface)`, `.fill(asset("splash.png"))`,
    /// `.fill(Fill::along(90.0, [(0.0, top), (1.0, foot)]))`. A list lies one over the other.
    #[must_use]
    fn fill(mut self, ground: impl Into<Fills>) -> Self {
        self.paint_mut().fill = Some(ground.into().0);
        self
    }

    /// No ground, for what has one by itself: a button, a card.
    #[must_use]
    fn no_fill(mut self) -> Self {
        self.paint_mut().fill = Some(Vec::new());
        self
    }

    /// The colour of its words and icons, and of all in it that say none of their own.
    #[must_use]
    fn ink(mut self, color: impl Into<Color>) -> Self {
        self.paint_mut().ink = Some(color.into());
        self
    }

    /// One step back, for words that matter less, in a `when`.
    #[must_use]
    fn muted(self) -> Self {
        self.ink(Color::Muted)
    }

    /// The line around it, inside its room: `.edge(1.0, Color::Line)`, or on one side,
    /// `.edge(Sides::bottom(1.0), Color::Line)`. Along the outline of an area it is the line itself.
    #[must_use]
    fn edge(mut self, width: impl Into<Sides>, color: impl Into<Color>) -> Self {
        self.paint_mut().edge = Some(Edge { width: width.into(), color: color.into() });
        self
    }

    /// How round it is: `.corners(8.0)`, `.corners(Corners::Card)`.
    #[must_use]
    fn corners(mut self, corners: impl Into<Corners>) -> Self {
        self.paint_mut().corners = Some(corners.into());
        self
    }

    /// It stands a little over what is under it.
    #[must_use]
    fn raised(mut self) -> Self {
        self.paint_mut().shade = Some(Shade::Raised);
        self
    }

    /// It floats far over what is under it.
    #[must_use]
    fn floating(mut self) -> Self {
        self.paint_mut().shade = Some(Shade::Floating);
        self
    }

    /// It lies flat, for what stands higher by itself.
    #[must_use]
    fn flat(mut self) -> Self {
        self.paint_mut().shade = Some(Shade::Flat);
        self
    }

    /// From 0, gone, to 1.
    #[must_use]
    fn opacity(mut self, amount: impl Into<Amount>) -> Self {
        self.paint_mut().opacity = Some(amount.into());
        self
    }

    /// In degrees, the way a clock runs.
    #[must_use]
    fn turn(mut self, degrees: impl Into<Amount>) -> Self {
        self.paint_mut().turn = Some(degrees.into());
        self
    }

    /// 1 is its own size.
    #[must_use]
    fn scale(mut self, amount: impl Into<Amount>) -> Self {
        self.paint_mut().scale = Some(amount.into());
        self
    }

    /// So many points to the right and down from where it stands.
    #[must_use]
    fn shift(mut self, right: impl Into<Amount>, down: impl Into<Amount>) -> Self {
        self.paint_mut().shift = Some([right.into(), down.into()]);
        self
    }

    /// Where it stands in its [`stack`](super::stack), across and down: 0 at the start, 1 at the
    /// end, `.at(0.5, 0.5)` in the middle. It stays inside: at 1 its own right edge is at the end.
    /// `.by(..)` puts another point of it there.
    #[must_use]
    fn at(mut self, across: impl Into<Amount>, down: impl Into<Amount>) -> Self {
        self.paint_mut().at = Some([across.into(), down.into()]);
        self
    }

    /// Which point of itself stands at [`Painted::at`], in shares of itself: words that begin at a
    /// third of a time line, `.at(0.33, 0.5).by(0.0, 0.5)`, a mark whose middle is on the place of a
    /// value, `.at(x.over(0.0, 1.0), 0.0).by(0.5, 0.0)`.
    #[must_use]
    fn by(mut self, across: f32, down: f32) -> Self {
        self.paint_mut().by = Some([across, down]);
        self
    }

    /// What stands over its edges is cut, along straight lines: in a round corner a picture or a surface of a
    /// drawing says its own `round`.
    #[must_use]
    fn cuts(mut self) -> Self {
        self.paint_mut().cuts = Some(true);
        self
    }

    /// Only this part of it is seen, in shares of it: from the left and the top to the right and the
    /// foot. `.part(0.0, 0.0, at.over(0.0, 1.0), 1.0)` wipes it open from the left.
    #[must_use]
    fn part(
        mut self,
        left: impl Into<Amount>,
        top: impl Into<Amount>,
        right: impl Into<Amount>,
        foot: impl Into<Amount>,
    ) -> Self {
        self.paint_mut().part = Some([left.into(), top.into(), right.into(), foot.into()]);
        self
    }

    /// Not seen and not to be clicked, and its place stays. What a `when` of the pointer shows is
    /// reached with Tab all the same, and seen for as long as it has the keyboard.
    #[must_use]
    fn hidden(mut self) -> Self {
        self.paint_mut().is_hidden = Some(true);
        self
    }

    /// Seen again, in a `when`.
    #[must_use]
    fn shown(mut self) -> Self {
        self.paint_mut().is_hidden = Some(false);
        self
    }

    /// The pointer over it.
    #[must_use]
    fn cursor(mut self, cursor: Cursor) -> Self {
        self.paint_mut().cursor = Some(cursor);
        self
    }
}

/// How bold strong words are.
const STRONG: u16 = 600;

/// What changes where something stands and how much room it takes.
pub trait Roomed: Sized {
    #[doc(hidden)]
    fn room_mut(&mut self) -> &mut Room;

    /// Between its children: `.gap(Space::Small)`, `.gap(6.0)`.
    #[must_use]
    fn gap(mut self, distance: impl Into<Dist>) -> Self {
        self.room_mut().gap = Some([distance.into(); 2]);
        self
    }

    /// Between its children beside each other, and below each other.
    #[must_use]
    fn gaps(mut self, across: impl Into<Dist>, down: impl Into<Dist>) -> Self {
        self.room_mut().gap = Some([across.into(), down.into()]);
        self
    }

    /// Around its children: `.pad(Space::Large)`, `.pad(Pads::of(12.0, 6.0))`.
    #[must_use]
    fn pad(mut self, pads: impl Into<Pads>) -> Self {
        self.room_mut().pad = Some(pads.into());
        self
    }

    /// `.width(240.0)`, or a share of the room it is given: `.width(share(0.5))`.
    #[must_use]
    fn width(mut self, width: impl Into<Length>) -> Self {
        self.room_mut().width = Some(width.into());
        self
    }

    /// As [`Roomed::width`].
    #[must_use]
    fn height(mut self, height: impl Into<Length>) -> Self {
        self.room_mut().height = Some(height.into());
        self
    }

    /// No wider than this, in points.
    #[must_use]
    fn max_width(mut self, points: f32) -> Self {
        self.room_mut().most_width = Some(points);
        self
    }

    /// No higher than this, in points.
    #[must_use]
    fn max_height(mut self, points: f32) -> Self {
        self.room_mut().most_height = Some(points);
        self
    }

    /// At least so wide, in points.
    #[must_use]
    fn min_width(mut self, points: f32) -> Self {
        self.room_mut().least_width = Some(points);
        self
    }

    /// At least so high, in points.
    #[must_use]
    fn min_height(mut self, points: f32) -> Self {
        self.room_mut().least_height = Some(points);
        self
    }

    /// Its width by its height: `.ratio(16.0 / 9.0)`.
    #[must_use]
    fn ratio(mut self, ratio: f32) -> Self {
        self.room_mut().ratio = Some(ratio);
        self
    }

    /// Takes so many shares of the space left over; 0 takes none.
    #[must_use]
    fn grow_by(mut self, shares: f32) -> Self {
        self.room_mut().grow = Some(shares);
        self
    }

    /// Its children run across: a column that is a row where it is wide.
    #[must_use]
    fn across(mut self) -> Self {
        self.room_mut().runs = Some(Axis::Across);
        self
    }

    /// Its children run down: a row that is a column where it is narrow.
    #[must_use]
    fn down(mut self) -> Self {
        self.room_mut().runs = Some(Axis::Down);
        self
    }

    /// Where its children stand in the direction they run in: `.spread(Spread::Between)`.
    #[must_use]
    fn spread(mut self, spread: Spread) -> Self {
        self.room_mut().spread = Some(spread);
        self
    }

    /// Where its children stand across the direction they run in: `.align(Align::Center)`.
    #[must_use]
    fn align(mut self, align: Align) -> Self {
        self.room_mut().align = Some(align);
        self
    }

    /// Where it stands itself across the direction it runs in, whatever its parent says.
    #[must_use]
    fn stands(mut self, align: Align) -> Self {
        self.room_mut().stands = Some(align);
        self
    }

    /// The columns of a [`grid`](super::grid) or a [`table`](super::table):
    /// `.columns([Column::Points(40.0), Column::Share(1.0), Column::Fit])`.
    #[must_use]
    fn columns(mut self, columns: impl IntoIterator<Item = Column>) -> Self {
        self.room_mut().columns = Some(columns.into_iter().collect());
        self
    }

    /// A [`grid`](super::grid) with as many equal columns as have at least this width.
    #[must_use]
    fn cells_from(mut self, least_width: f32) -> Self {
        self.room_mut().least_cell = Some(least_width);
        self
    }

    /// Takes so many columns of the grid it is in.
    #[must_use]
    fn span(mut self, columns: u16) -> Self {
        self.room_mut().span = Some(columns);
        self
    }

    /// Stays at the top of what scrolls while its part passes.
    #[must_use]
    fn sticks(mut self) -> Self {
        self.room_mut().sticks = Some(true);
        self
    }

    /// In a row without room for all, those with the highest number go first, whole.
    #[must_use]
    fn goes_first(mut self, rank: u16) -> Self {
        self.room_mut().rank = Some(rank);
        self
    }

    /// How a [`scroll`](super::scroll) scrolls: `.scrolls(Scrolls::across())`, or
    /// `.scrolls(Scrolls::down().following())` for a chat.
    #[must_use]
    fn scrolls(mut self, way: Scrolls) -> Self {
        self.room_mut().scrolls = Some(way);
        self
    }

    /// Not there: no place, no gap. Where it eases, it folds.
    #[must_use]
    fn gone(mut self) -> Self {
        self.room_mut().is_gone = Some(true);
        self
    }

    /// There again, in a `when`.
    #[must_use]
    fn there(mut self) -> Self {
        self.room_mut().is_gone = Some(false);
        self
    }

    /// How its words are set: `.letters(32.0)` for their size alone,
    /// `.letters(Letters::default().weight(800).spacing(-0.02))` for the rest.
    #[must_use]
    fn letters(mut self, letters: impl Into<Letters>) -> Self {
        self.room_mut().letters.get_or_insert_default().lay(letters.into());
        self
    }

    /// Bolder, in a `when`: `.when(Selected, |look| look.strong())`.
    #[must_use]
    fn strong(self) -> Self {
        self.letters(Letters { weight: Some(STRONG), ..Letters::default() })
    }
}

/// The paint a `.when(Hover, |look| ..)` changes.
#[derive(Clone, Debug, Default)]
pub struct Paints(pub(crate) Paint);

impl Painted for Paints {
    fn paint_mut(&mut self) -> &mut Paint {
        &mut self.0
    }
}

/// A whole look: what a `.when(narrow(520.0), |look| ..)` changes, and a look with a name:
///
/// ```ignore
/// fn tile(look: Style) -> Style {
///     look.fill(Color::Surface).corners(Corners::Tile).pad(Space::Medium)
/// }
///
/// column(face).styled(tile)
/// ```
#[derive(Clone, Debug, Default)]
pub struct Style {
    pub(crate) paint: Paint,
    pub(crate) room: Room,
}

impl Painted for Style {
    fn paint_mut(&mut self) -> &mut Paint {
        &mut self.paint
    }
}

impl Roomed for Style {
    fn room_mut(&mut self) -> &mut Room {
        &mut self.room
    }
}

/// A share of the room something is given: `.width(share(0.5))`.
pub fn share(amount: impl Into<Amount>) -> Length {
    Length { to: amount.into(), is_share: true }
}

/// One of the theme's spaces in points is the app's to say, so a view keeps it by its name.
pub(super) const fn named(own: Dist) -> Option<Space> {
    match own {
        Dist::Named(own) => Some(own),
        Dist::Points(_) => None,
    }
}
