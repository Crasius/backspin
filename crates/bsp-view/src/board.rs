//! The arithmetic of a board ([`Kind::Board`]): where a part stands, and what a moved or a sized
//! one lands on. All of it in the board's units; a painter knows how many points one is.
//!
//! - **Landing.** An edge or the middle of a moved part lands on the edges and the middle of the
//!   board and of the other parts within [`NEAR`] points, else on the board's step.
//! - **Sizing** moves the right edge, the bottom one, or both; a part that keeps its shape is sized
//!   as a whole.
//! - **What an add-on sends is checked** ([`Cell::checked`]): a part outside the board stands at
//!   its edge, and one without a size has the least.
//!
//! [`Kind::Board`]: backspin_contract::view::Kind::Board

use backspin_contract::view::{BoardPart, Sizing};

/// How near a stop an edge lands on it, in points: as the player's layers do.
pub const NEAR: f32 = 8.0;
/// A step of the arrows on a board without one, as a share of its width.
const SHARE: f32 = 0.01;
/// Two places nearer than this are one.
const SAME: f32 = 1e-3;

/// Where a part stands, in the board's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub at: [f32; 2],
    pub size: [f32; 2],
}

/// The board a part moves on, in its units.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub size: [f32; 2],
    /// Zero for none.
    pub step: f32,
    /// [`NEAR`] in units; zero while Alt is held.
    pub near: f32,
}

/// The stops a part landed on: across and down.
pub type Stops = [Option<f32>; 2];

fn finite(own: f32, other: f32) -> f32 {
    if own.is_finite() { own } else { other }
}

/// The least size of `part`.
pub fn least(part: &BoardPart) -> [f32; 2] {
    part.least.map(|own| if own.is_finite() && own > 0.0 { own } else { 1.0 })
}

impl Cell {
    /// Where the part stands on a board of `size`, whatever the add-on says (module doc).
    pub fn checked(part: &BoardPart, size: [f32; 2]) -> Self {
        let least = least(part);
        let mut own = Self { at: part.at, size: part.size };
        for axis in 0..2 {
            let low = least[axis].min(size[axis]);
            own.size[axis] = finite(own.size[axis], low).clamp(low, size[axis]);
            own.at[axis] = finite(own.at[axis], 0.0).clamp(0.0, size[axis] - own.size[axis]);
        }
        own
    }

    fn span(&self, axis: usize) -> [f32; 3] {
        let (low, size) = (self.at[axis], self.size[axis]);
        [low, low + size / 2.0, low + size]
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        (0..2).all(|axis| {
            let ([low, _, high], [start, _, end]) = (self.span(axis), other.span(axis));
            low + SAME < end && start + SAME < high
        })
    }
}

impl Field {
    /// The nearest step to `own` that is at most `most`.
    fn on_step(&self, own: f32, most: f32) -> f32 {
        if self.step <= 0.0 {
            return own.clamp(0.0, most);
        }
        let last = ((most + SAME) / self.step).floor() * self.step;
        ((own / self.step).round() * self.step).clamp(0.0, last.max(0.0))
    }

    fn is_on_step(&self, own: f32) -> bool {
        self.step <= 0.0 || (own - (own / self.step).round() * self.step).abs() < SAME
    }

    /// The place nearest `own` in `least..=most` that puts one of `points` (as far from it) on a
    /// stop of this axis, and the stop.
    fn land(
        &self,
        (own, axis): (f32, usize),
        points: &[f32],
        (least, most): (f32, f32),
        others: &[Cell],
    ) -> Option<(f32, f32)> {
        if self.near <= 0.0 {
            return None;
        }
        let whole = Cell { at: [0.0; 2], size: self.size };
        let stops = std::iter::once(&whole).chain(others).flat_map(|cell| cell.span(axis));
        let places = stops.flat_map(|stop| points.iter().map(move |point| (stop - point, stop)));
        let fitting = places.filter(|(place, _)| {
            (place - own).abs() <= self.near
                && (least - SAME..=most + SAME).contains(place)
                && self.is_on_step(*place)
        });
        fitting.min_by(|a, b| (a.0 - own).abs().total_cmp(&(b.0 - own).abs()))
    }

    /// `cell` with its corner moved to `to`.
    pub fn moved(&self, cell: Cell, to: [f32; 2], others: &[Cell]) -> (Cell, Stops) {
        let (mut moved, mut stops) = (cell, Stops::default());
        for axis in 0..2 {
            let (size, most) = (cell.size[axis], self.size[axis] - cell.size[axis]);
            let own = to[axis].clamp(0.0, most);
            let landed = self.land((own, axis), &[0.0, size / 2.0, size], (0.0, most), others);
            moved.at[axis] = landed.map_or_else(|| self.on_step(own, most), |landed| landed.0);
            stops[axis] = landed.map(|landed| landed.1);
        }
        (moved, stops)
    }

    /// `cell` with the edges `which` (right, bottom) moved to `to`.
    pub fn sized(
        &self,
        cell: Cell,
        (which, to): ([bool; 2], [f32; 2]),
        (least, sizing): ([f32; 2], Sizing),
        others: &[Cell],
    ) -> (Cell, Stops) {
        let (mut sized, mut stops) = (cell, Stops::default());
        if sizing == Sizing::Shape {
            let parts = [0, 1].map(|axis| (to[axis] - cell.at[axis]) / cell.size[axis]);
            let low = (least[0] / cell.size[0]).max(least[1] / cell.size[1]);
            let room = [0, 1].map(|axis| (self.size[axis] - cell.at[axis]) / cell.size[axis]);
            let high = room[0].min(room[1]);
            let scale = parts[0].max(parts[1]).clamp(low.min(high), high);
            sized.size = cell.size.map(|own| own * scale);
            return (sized, stops);
        }
        for axis in (0..2).filter(|axis| which[*axis]) {
            let low = cell.at[axis] + least[axis];
            let own = to[axis].clamp(low.min(self.size[axis]), self.size[axis]);
            let landed = self.land((own, axis), &[0.0], (low, self.size[axis]), others);
            let edge = landed.map_or_else(|| self.on_step(own, self.size[axis]), |at| at.0);
            sized.size[axis] = edge.max(low) - cell.at[axis];
            stops[axis] = landed.map(|landed| landed.1);
        }
        (sized, stops)
    }

    /// `from` after the arrows pushed it `by` steps across and down: moved, or sized where `sizes`.
    pub fn stepped(&self, from: Cell, part: &BoardPart, (by, sizes): ([f32; 2], bool)) -> Cell {
        let step = if self.step > 0.0 { self.step } else { self.size[0] * SHARE };
        let by = by.map(|own| own * step);
        // A step lands on no stop, or it would be swallowed.
        let field = Self { near: 0.0, ..*self };
        if !sizes {
            return field.moved(from, [from.at[0] + by[0], from.at[1] + by[1]], &[]).0;
        }
        if part.sizing == Sizing::No {
            return from;
        }
        let to = [0, 1].map(|axis| from.at[axis] + from.size[axis] + by[axis]);
        let which = by.map(|own| own != 0.0);
        // The larger share counts for a part that keeps its shape: one step less on both.
        let is_smaller = part.sizing == Sizing::Shape && by[0].min(by[1]) < 0.0;
        let less = |axis: usize| step * f32::from(is_smaller && by[axis] == 0.0);
        let to = [to[0] - less(0), to[1] - less(1)];
        field.sized(from, (which, to), (least(part), part.sizing), &[]).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOARD: Field = Field { size: [200.0, 100.0], step: 0.0, near: 5.0 };

    fn cell(at: [f32; 2], size: [f32; 2]) -> Cell {
        Cell { at, size }
    }

    #[test]
    fn whatever_an_add_on_says_the_part_stands_on_the_board() {
        let part = |at, size, least| {
            let part = BoardPart { at, size, least, ..BoardPart::default() };
            Cell::checked(&part, BOARD.size)
        };
        assert_eq!(part([190.0, -4.0], [20.0, 20.0], [5.0; 2]), cell([180.0, 0.0], [20.0; 2]));
        let odd = part([f32::NAN, f32::INFINITY], [f32::NAN, 900.0], [0.0, -1.0]);
        assert_eq!(odd, cell([0.0, 0.0], [1.0, 100.0]));
    }

    #[test]
    fn a_moved_part_lands_on_what_is_near_else_on_the_step_and_stays_on_the_board() {
        let own = cell([0.0; 2], [20.0, 10.0]);
        let other = cell([100.0, 40.0], [20.0, 10.0]);
        let (moved, stops) = BOARD.moved(own, [77.0, 62.0], &[other]);
        assert_eq!(moved.at, [80.0, 62.0], "its right edge on the other's left one");
        assert_eq!(stops, [Some(100.0), None]);
        let free = Field { near: 0.0, ..BOARD };
        assert_eq!(free.moved(own, [77.0, 62.0], &[other]).0.at, [77.0, 62.0]);
        let grid = Field { step: 11.0, ..free };
        assert_eq!(grid.moved(own, [30.0, 999.0], &[]).0.at, [33.0, 88.0]);
        assert!(moved.overlaps(&cell([90.0, 60.0], [20.0, 20.0])));
        assert!(!moved.overlaps(&cell([100.0, 60.0], [20.0, 20.0])), "side by side");
    }

    #[test]
    fn a_sized_part_keeps_its_corner_its_least_and_its_shape_when_it_has_to() {
        let own = cell([10.0, 10.0], [40.0, 20.0]);
        let to = |which, to, sizing| BOARD.sized(own, (which, to), ([8.0; 2], sizing), &[]).0;
        assert_eq!(to([true, false], [70.0, 90.0], Sizing::Free), cell([10.0; 2], [60.0, 20.0]));
        assert_eq!(to([true, true], [0.0, 0.0], Sizing::Free).size, [8.0; 2]);
        assert_eq!(to([true, true], [90.0, 20.0], Sizing::Shape).size, [80.0, 40.0]);
        assert_eq!(to([true, true], [999.0, 999.0], Sizing::Shape).size, [180.0, 90.0]);
    }
}
