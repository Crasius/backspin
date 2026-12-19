//! The geometry of the Sharper regions board (`crate::ui::regions`): what a drag and a key make of
//! a region, in the model's units (`bsp_model::settings::REGION_UNIT`ths of the picture's sides),
//! so the board's pixels never reach the settings.
//!
//! - **Draw**: a drag across the picture spans a region between where it began and where the
//!   pointer is ([`spanned`]).
//! - **Move**: a drag of a region, or the arrows, shifts it ([`moved`]); it stops at the
//!   picture's edges and keeps its size.
//! - **Resize**: a drag of a corner spans the region anew from the opposite corner
//!   ([`resized`]); Shift with the arrows moves the bottom right corner ([`grown`]).
//!
//! Every result is a region the settings hold as it is: inside the picture and at least
//! `MIN_REGION_SIDE` wide and high (`SharpRegion::normalized`).

use bsp_model::settings::{MIN_REGION_SIDE, REGION_UNIT, SharpRegion, Sharpness};

/// A place on the picture, in the model's units from its top left corner.
pub type Point = (u16, u16);

/// What one arrow press moves or grows a region by: 1 % of the picture's side (our own number:
/// a hundred presses cross the picture, and Shift with an arrow reaches the least size in two).
pub const KEY_STEP: i32 = 100;

/// A corner of a region, the grip a resize holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [Self::TopLeft, Self::TopRight, Self::BottomLeft, Self::BottomRight];

    const fn is_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    const fn is_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    /// Where the corner of `region` lies.
    pub const fn of(self, region: SharpRegion) -> Point {
        let x = if self.is_left() { region.x } else { region.x.saturating_add(region.width) };
        let y = if self.is_top() { region.y } else { region.y.saturating_add(region.height) };
        (x, y)
    }

    /// The corner across the region.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::TopLeft => Self::BottomRight,
            Self::TopRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopRight,
            Self::BottomRight => Self::TopLeft,
        }
    }
}

/// One side of a spanned region: from `fixed` towards `to`, at least the least side long.
fn side(fixed: u16, to: u16) -> (u16, u16) {
    let (low, high) = (fixed.min(to), fixed.max(to).min(REGION_UNIT));
    if high - low >= MIN_REGION_SIDE {
        (low, high - low)
    } else if to >= fixed {
        (low.min(REGION_UNIT - MIN_REGION_SIDE), MIN_REGION_SIDE)
    } else {
        (high.saturating_sub(MIN_REGION_SIDE), MIN_REGION_SIDE)
    }
}

/// The region between `fixed` and `to` (module doc, Draw). Shorter than the least side, it
/// grows from `fixed` towards `to`.
pub fn spanned(fixed: Point, to: Point, strength: Sharpness) -> SharpRegion {
    let (x, width) = side(fixed.0, to.0);
    let (y, height) = side(fixed.1, to.1);
    SharpRegion { x, y, width, height, strength }.normalized()
}

fn shifted(at: u16, by: i32, most: u16) -> u16 {
    let to = i32::from(at).saturating_add(by).clamp(0, i32::from(most));
    u16::try_from(to).unwrap_or(most)
}

/// `region` shifted by `(dx, dy)`, kept inside the picture at its size (module doc, Move).
pub fn moved(region: SharpRegion, (dx, dy): (i32, i32)) -> SharpRegion {
    let region = region.normalized();
    SharpRegion {
        x: shifted(region.x, dx, REGION_UNIT - region.width),
        y: shifted(region.y, dy, REGION_UNIT - region.height),
        ..region
    }
}

/// `region` with its `corner` at `to`; the opposite corner stays (module doc, Resize).
pub fn resized(region: SharpRegion, corner: Corner, to: Point) -> SharpRegion {
    spanned(corner.opposite().of(region), to, region.strength)
}

/// `region` with its bottom right corner shifted by `(dx, dy)`; the top left one stays.
pub fn grown(region: SharpRegion, (dx, dy): (i32, i32)) -> SharpRegion {
    let region = region.normalized();
    let least = MIN_REGION_SIDE;
    let width = shifted(region.width, dx, REGION_UNIT - region.x).max(least);
    let height = shifted(region.height, dy, REGION_UNIT - region.y).max(least);
    SharpRegion { width, height, ..region }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn region(x: u16, y: u16, width: u16, height: u16) -> SharpRegion {
        SharpRegion { x, y, width, height, strength: Sharpness::Medium }
    }

    #[test]
    fn a_drag_spans_a_region_in_every_direction_and_never_a_smaller_one_than_the_least() {
        let medium = Sharpness::Medium;
        assert_eq!(
            spanned((1_000, 2_000), (4_000, 2_500), medium),
            region(1_000, 2_000, 3_000, 500)
        );
        assert_eq!(
            spanned((4_000, 2_500), (1_000, 2_000), medium),
            region(1_000, 2_000, 3_000, 500)
        );
        // A click without a way: the least region, grown towards the pointer.
        assert_eq!(spanned((5_000, 5_000), (5_000, 5_000), medium), region(5_000, 5_000, 200, 200));
        assert_eq!(spanned((5_000, 5_000), (4_950, 4_990), medium), region(4_800, 4_800, 200, 200));
        // At the picture's edge it stays inside.
        assert_eq!(spanned((9_950, 0), (10_000, 60), medium), region(9_800, 0, 200, 200));
        assert_eq!(spanned((50, 9_990), (0, 9_900), medium), region(0, 9_790, 200, 200));
    }

    #[test]
    fn a_move_keeps_the_size_and_stops_at_the_edges() {
        let centre = SharpRegion::CENTRE;
        assert_eq!(moved(centre, (-KEY_STEP, KEY_STEP)), region(3_400, 3_600, 3_000, 3_000));
        assert_eq!(moved(centre, (-9_000, 9_000)), region(0, 7_000, 3_000, 3_000));
        assert_eq!(moved(centre, (i32::MAX, i32::MIN)), region(7_000, 0, 3_000, 3_000));
    }

    #[test]
    fn a_corner_resizes_against_the_opposite_one_and_may_cross_it() {
        let centre = SharpRegion::CENTRE;
        assert_eq!(Corner::TopLeft.of(centre), (3_500, 3_500));
        assert_eq!(Corner::BottomRight.of(centre), (6_500, 6_500));
        assert_eq!(
            resized(centre, Corner::TopLeft, (1_000, 3_000)),
            region(1_000, 3_000, 5_500, 3_500)
        );
        assert_eq!(
            resized(centre, Corner::TopRight, (8_000, 3_400)),
            region(3_500, 3_400, 4_500, 3_100)
        );
        // Dragged past the opposite corner, the region turns over instead of vanishing.
        assert_eq!(
            resized(centre, Corner::BottomRight, (2_000, 3_000)),
            region(2_000, 3_000, 1_500, 500)
        );
        assert_eq!(
            resized(centre, Corner::BottomLeft, (6_490, 3_500)),
            region(6_300, 3_500, 200, 200)
        );
        for corner in Corner::ALL {
            assert_eq!(resized(centre, corner, corner.of(centre)), centre, "{corner:?}");
        }
    }

    #[test]
    fn shift_with_the_arrows_moves_the_bottom_right_corner() {
        let centre = SharpRegion::CENTRE;
        assert_eq!(grown(centre, (KEY_STEP, 0)), region(3_500, 3_500, 3_100, 3_000));
        assert_eq!(grown(centre, (0, -KEY_STEP)), region(3_500, 3_500, 3_000, 2_900));
        assert_eq!(grown(centre, (-9_000, 9_000)), region(3_500, 3_500, 200, 6_500));
    }
}
