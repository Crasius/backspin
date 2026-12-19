//! The grid inside the keys (`super`): the quarter key units on the keyboard's box as the canvas
//! draws it ([`Grid::of`]), and where a cap lands on the quarter grid while it is moved or sized,
//! on the edges and centres of the other shown caps (module doc of `super`, Pointer).

use bsp_input::keys::Layout;
use bsp_model::clip::overlay::{CapCell, CapKey};
use egui::{Pos2, Rect, Vec2, vec2};

use crate::snap::{Guides, SNAP};

/// What a press on a cap holds while the pointer is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CapGrip {
    /// The cap, held this far from its top left corner.
    Move(Vec2),
    /// The right edge's handle, held this far right of the edge.
    Width(f32),
    /// The bottom edge's handle, held this far under the edge.
    Height(f32),
}

/// A drag of a cap: the cap, what holds it and its cell when the drag began. The grid holds
/// while it lasts: the model changes only on the drop, and the canvas does not zoom meanwhile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapDrag {
    pub key: CapKey,
    pub grip: CapGrip,
    pub from: CapCell,
}

/// Where the grid of quarter units stands on screen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Grid {
    pub(super) origin: Pos2,
    /// A quarter unit in points.
    pub(super) quarter: f32,
}

impl Grid {
    /// The grid of `layout` drawn with its box at `keys`.
    pub(super) fn of(keys: Rect, layout: &Layout) -> Self {
        let quarter = keys.height() / f32::from(layout.height.max(1));
        let corner = vec2(f32::from(layout.origin.0), f32::from(layout.origin.1));
        Self { origin: keys.min - corner * quarter, quarter }
    }

    pub(super) fn rect(self, cell: CapCell) -> Rect {
        let min = self.origin + vec2(f32::from(cell.x), f32::from(cell.y)) * self.quarter;
        Rect::from_min_size(min, vec2(f32::from(cell.w), f32::from(cell.h)) * self.quarter)
    }

    /// `points` from the room's corner as whole quarters.
    pub(super) fn quarters(self, points: f32) -> i32 {
        #[expect(clippy::cast_possible_truncation, reason = "a stage is a few thousand points")]
        let quarters = (points / self.quarter).round() as i32;
        quarters
    }
}

/// `value` as a cell coordinate in `0..=most`.
fn coordinate(value: i32, most: u16) -> u16 {
    u16::try_from(value.clamp(0, i32::from(most))).unwrap_or(0)
}

/// `value` as a cap's side in `least..=most`.
fn side(value: i32, (least, most): (u8, u8)) -> u8 {
    u8::try_from(value.clamp(i32::from(least), i32::from(most))).unwrap_or(least)
}

/// The cell `cell` with its corner at `x`, `y` quarters, kept in the room.
pub(super) fn moved_to(cell: CapCell, x: i32, y: i32) -> CapCell {
    let most = (CapCell::ROOM.0 - u16::from(cell.w), CapCell::ROOM.1 - u16::from(cell.h));
    CapCell { x: coordinate(x, most.0), y: coordinate(y, most.1), ..cell }
}

/// The cell `cell` `w` wide and `h` high, kept in the room.
pub(super) fn sized_to(cell: CapCell, w: i32, h: i32) -> CapCell {
    let room = (CapCell::ROOM.0 - cell.x, CapCell::ROOM.1 - cell.y);
    let most_w = u8::try_from(room.0).unwrap_or(u8::MAX).min(CapCell::MAX_WIDTH);
    let most_h = u8::try_from(room.1).unwrap_or(u8::MAX).min(CapCell::MAX_HEIGHT);
    CapCell {
        w: side(w, (CapCell::MIN_SIDE, most_w.max(CapCell::MIN_SIDE))),
        h: side(h, (CapCell::MIN_SIDE, most_h.max(CapCell::MIN_SIDE))),
        ..cell
    }
}

/// A span's low edge, centre and high edge on one axis, in half quarters.
fn halves(low: u16, length: u8) -> [i32; 3] {
    let (low, length) = (i32::from(low) * 2, i32::from(length) * 2);
    [low, low + length / 2, low + length]
}

/// Half quarters as points from the room's corner.
fn points(halves: i32, quarter: f32) -> f32 {
    ui_theme::narrow(f64::from(halves)) / 2.0 * quarter
}

/// The low edge, in whole quarters, nearest `at` (in points from the room's corner) that puts
/// one of the span's points (its low edge, centre and high edge, `offsets` from the low edge in
/// half quarters) on one of `stops` within [`SNAP`] points, and that stop; a low edge between
/// two quarters does not land.
fn snap_axis(at: f32, offsets: [i32; 3], stops: &[[i32; 3]], quarter: f32) -> Option<(i32, i32)> {
    let mut best: Option<(f32, i32, i32)> = None;
    for stop in stops.iter().flatten() {
        for offset in offsets {
            let low = stop - offset;
            let way = (points(low, quarter) - at).abs();
            if low % 2 == 0 && way <= SNAP && best.is_none_or(|(known, _, _)| way < known) {
                best = Some((way, low / 2, *stop));
            }
        }
    }
    best.map(|(_, low, stop)| (low, stop))
}

/// The cell a drag of `drag` puts its cap at with the pointer at `pointer` on `grid`: on the
/// stops of the shown caps `others` within [`SNAP`] points unless `is_free` (Alt), else on the
/// nearest quarter; and the lines it landed on.
pub(super) fn dragged(
    drag: CapDrag,
    pointer: Pos2,
    grid: Grid,
    others: &[CapCell],
    is_free: bool,
) -> (CapCell, Guides) {
    let from = drag.from;
    let at = pointer - grid.origin;
    let quarter = grid.quarter;
    let stops = |axis: usize| -> Vec<[i32; 3]> {
        if is_free {
            return Vec::new();
        }
        let span = |other: &CapCell| {
            if axis == 0 { halves(other.x, other.w) } else { halves(other.y, other.h) }
        };
        others.iter().map(span).collect()
    };
    let mut guides = Guides::default();
    let mut line = |axis: usize, stop: i32| {
        let origin = if axis == 0 { grid.origin.x } else { grid.origin.y };
        let at = Some(origin + points(stop, quarter));
        if axis == 0 {
            guides.x = at;
        } else {
            guides.y = at;
        }
    };
    let cell = match drag.grip {
        CapGrip::Move(held) => {
            let corner = at - held;
            let mut low = [0; 2];
            for (axis, low) in low.iter_mut().enumerate() {
                let length = if axis == 0 { from.w } else { from.h };
                *low = match snap_axis(corner[axis], halves(0, length), &stops(axis), quarter) {
                    Some((snapped, stop)) => {
                        line(axis, stop);
                        snapped
                    }
                    None => grid.quarters(corner[axis]),
                };
            }
            moved_to(from, low[0], low[1])
        }
        CapGrip::Width(held) | CapGrip::Height(held) => {
            let axis = usize::from(matches!(drag.grip, CapGrip::Height(_)));
            let start = if axis == 0 { from.x } else { from.y };
            let edge = at[axis] - held;
            let high = match snap_axis(edge, [0, 0, 0], &stops(axis), quarter) {
                Some((high, stop)) => {
                    line(axis, stop);
                    high
                }
                None => grid.quarters(edge),
            };
            let length = high - i32::from(start);
            if axis == 0 {
                sized_to(from, length, i32::from(from.h))
            } else {
                sized_to(from, i32::from(from.w), length)
            }
        }
    };
    (cell, guides)
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::overlay::KeyPos;

    use bsp_input::keys::layout;
    use egui::pos2;

    use super::*;

    fn grid() -> Grid {
        Grid { origin: pos2(100.0, 50.0), quarter: 10.0 }
    }

    /// A moved cap lands on the quarter grid and on another cap's edge within the snap's reach;
    /// Alt only keeps the grid.
    #[test]
    fn a_dragged_cap_lands_on_the_grid_and_on_another_caps_edge() {
        let q = layout::home(CapKey::Key(KeyPos::Q)).unwrap();
        let w = layout::home(CapKey::Key(KeyPos::W)).unwrap();
        let drag =
            CapDrag { key: CapKey::Key(KeyPos::Q), grip: CapGrip::Move(Vec2::ZERO), from: q };
        // Dropped with its left edge 4 points right of quarter 13: the right edge of W (quarter
        // 14) is within 8 points, so it lands there.
        let pointer = grid().origin + vec2(134.0, 80.0);
        let (cell, guides) = dragged(drag, pointer, grid(), &[w], false);
        assert_eq!((cell.x, cell.y), (14, 8), "the left edge on W's right edge");
        assert_eq!(guides.x, Some(grid().origin.x + 140.0));
        let (free, guides) = dragged(drag, pointer, grid(), &[w], true);
        assert_eq!((free.x, guides), (13, Guides::default()), "Alt: on the grid, no snap");
    }

    /// The right edge's handle sizes the width alone and keeps the cap in its bounds; the bottom
    /// one the height.
    #[test]
    fn the_edge_handles_size_width_and_height_within_bounds() {
        let space = layout::home(CapKey::Key(KeyPos::SPACE)).unwrap();
        let drag =
            CapDrag { key: CapKey::Key(KeyPos::SPACE), grip: CapGrip::Width(0.0), from: space };
        let far = grid().origin + vec2(2000.0, 0.0);
        let (cell, _) = dragged(drag, far, grid(), &[], true);
        assert_eq!((cell.x, cell.w, cell.h), (space.x, CapCell::MAX_WIDTH, space.h));
        let wider = grid().origin + vec2(10.0 * 48.0, 0.0);
        assert_eq!(dragged(drag, wider, grid(), &[], true).0.w, 33);
        let drag = CapDrag { grip: CapGrip::Height(0.0), ..drag };
        let low = grid().origin + vec2(0.0, 10.0 * 30.0);
        assert_eq!(dragged(drag, low, grid(), &[], true).0.h, 10);
        assert_eq!(dragged(drag, grid().origin, grid(), &[], true).0.h, CapCell::MIN_SIDE);
    }

    /// The grid lies on the keyboard's box: its corner cell at the box's corner, a quarter the
    /// box's height over the layout's.
    #[test]
    fn the_grid_lies_on_the_keyboards_box() {
        let names = bsp_input::keys::KeyNames::default();
        let caps: Vec<_> = [KeyPos::W, KeyPos::A, KeyPos::S, KeyPos::D]
            .into_iter()
            .map(|key| bsp_model::clip::overlay::Cap::of(CapKey::Key(key)))
            .collect();
        let layout = bsp_input::keys::arrange(&caps, &[], &names);
        let size = vec2(f32::from(layout.width), f32::from(layout.height)) * 10.0;
        let keys = Rect::from_min_size(pos2(40.0, 30.0), size);
        let grid = Grid::of(keys, &layout);
        assert!((grid.quarter - 10.0).abs() < 1e-4);
        let a = layout::home(CapKey::Key(KeyPos::A)).unwrap();
        assert!((grid.rect(a).left() - keys.left()).abs() < 1e-3, "A at the box's left edge");
        let w = layout::home(CapKey::Key(KeyPos::W)).unwrap();
        assert!((grid.rect(w).top() - keys.top()).abs() < 1e-3, "W at its top");
    }
}
