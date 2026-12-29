//! The soft shade under a surface that stands over what is under it.
//!
//! - **The app's own numbers.** What floats has the shade of the app's popups
//!   (`ui_theme::theme::style::popup_shadow`: 12 points down, 32 soft), what is raised that of the
//!   small things it lays over a page (`ui-library`'s day rail: 4 down, 12 soft), both in the
//!   theme's shadow colour. On its way between them it is between them.
//! - **The same edge as egui's.** It fades evenly over its softness, half of it inside, round
//!   where the corners are.
//! - **Of a form that is no rectangle and no circle** the shade is worked out on a grid: how much of
//!   the form lies in a square as wide as the shade is soft, which is the same even edge on a
//!   straight side, and right where the form bends inwards or has a hole.

use bsp_view::{Form, Pos, Rgba};

use super::body::quarter;
use super::{Mesh, faded, sub};

/// How far down a shade lies and how soft it is, in points.
type Drop = [f32; 2];

const FLAT: Drop = [0.0, 0.0];
const RAISED: Drop = [4.0, 12.0];
const FLOATS: Drop = [12.0, 32.0];

/// The cells the softness of a shade is wide, and the most a grid has across or down.
const FINE: f32 = 6.0;
const MOST: f32 = 72.0;
/// How many lines a cell is measured on.
const LINES: usize = 2;

/// A shade in pixels.
#[derive(Clone, Copy)]
pub(super) struct Cast {
    down: f32,
    soft: f32,
    colour: [u8; 4],
}

impl Cast {
    pub fn new(shade: f32, per_point: f32, shadow: Rgba) -> Self {
        let (from, to, part) = if shade <= 1.0 {
            (FLAT, RAISED, shade)
        } else {
            (RAISED, FLOATS, (shade - 1.0).min(1.0))
        };
        let [down, soft] = [0, 1].map(|at| (from[at] + (to[at] - from[at]) * part) * per_point);
        Self { down, soft: soft.max(1.0), colour: faded(shadow.0, shade.min(1.0)) }
    }
}

/// How much of a form lies in each cell of a grid, and what follows from it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shades {
    /// What lies left of and above each knot of the grid, in cells.
    sums: Vec<f32>,
    /// Where a line crosses the form.
    crossings: Vec<f32>,
}

/// A grid over a form and its shade: where it begins, how large a cell is, how many there are.
#[derive(Clone, Copy)]
struct Grid {
    at: [f32; 2],
    cell: f32,
    across: usize,
    down: usize,
}

impl Shades {
    pub fn lay(&mut self, mesh: &mut Mesh, form: &Form, per_point: f32, cast: Cast) {
        if cast.colour[3] == 0 {
            return;
        }
        let px = |at: Pos| [at.x * per_point, at.y * per_point + cast.down];
        match form {
            Form::Rect { rect, corners } => {
                let corners = corners.map(|own| (own * per_point).max(0.0));
                rounded(mesh, (px(rect.min), px(rect.max)), corners, cast);
            }
            Form::Circle { center, radius } => {
                let (centre, radius) = (px(*center), radius * per_point);
                let ends = (centre.map(|own| own - radius), centre.map(|own| own + radius));
                rounded(mesh, ends, [radius; 4], cast);
            }
            Form::Areas(areas) => self.areas(mesh, areas, &px, cast),
            Form::Open => {}
        }
    }

    fn areas(
        &mut self,
        mesh: &mut Mesh,
        areas: &[Vec<Pos>],
        px: &dyn Fn(Pos) -> [f32; 2],
        cast: Cast,
    ) {
        let points = || areas.iter().flatten().map(|at| px(*at));
        let ends = |pick: fn(f32, f32) -> f32, from: f32| {
            points().fold([from; 2], |own, at| [pick(own[0], at[0]), pick(own[1], at[1])])
        };
        let (min, max) = (ends(f32::min, f32::INFINITY), ends(f32::max, f32::NEG_INFINITY));
        let size = sub(max, min).map(|own| own + cast.soft);
        if !size.iter().all(|own| own.is_finite() && *own > cast.soft) {
            return;
        }
        let cell = (cast.soft / FINE).max(size[0].max(size[1]) / MOST);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "at most MOST")]
        let count = size.map(|own| (own / cell).ceil() as usize + 1);
        let at = min.map(|own| own - cast.soft / 2.0);
        let grid = Grid { at, cell, across: count[0], down: count[1] };
        self.measure(areas, px, grid);
        self.blurred(mesh, grid, cast);
    }

    /// Sums up how much of the areas lies in each cell.
    #[expect(clippy::cast_precision_loss, reason = "at most MOST cells")]
    fn measure(&mut self, areas: &[Vec<Pos>], px: &dyn Fn(Pos) -> [f32; 2], grid: Grid) {
        let wide = grid.across + 1;
        self.sums.clear();
        self.sums.resize(wide * (grid.down + 1), 0.0);
        for line in 0..grid.down * LINES {
            let y = grid.at[1] + (line as f32 + 0.5) / LINES as f32 * grid.cell;
            let Some(row) = self.sums.get_mut((line / LINES + 1) * wide..) else { return };
            for area in areas {
                self.crossings.clear();
                let next = area.iter().skip(1).chain(area.first());
                for (one, two) in area.iter().zip(next) {
                    let (one, two) = (px(*one), px(*two));
                    if (one[1] <= y) != (two[1] <= y) {
                        let part = (y - one[1]) / (two[1] - one[1]);
                        self.crossings.push(one[0] + (two[0] - one[0]) * part);
                    }
                }
                self.crossings.sort_unstable_by(f32::total_cmp);
                for ends in self.crossings.as_chunks::<2>().0 {
                    let [from, to] = ends.map(|own| (own - grid.at[0]) / grid.cell);
                    for (cell, sum) in row.iter_mut().skip(1).take(grid.across).enumerate() {
                        let cell = cell as f32;
                        *sum += (to.min(cell + 1.0) - from.max(cell)).max(0.0) / LINES as f32;
                    }
                }
            }
        }
        // Two areas over each other cast one shade.
        for at in wide..self.sums.len() {
            let own = self.sums.get(at).copied().unwrap_or_default().min(1.0);
            let of = |at: Option<usize>| {
                at.and_then(|at| self.sums.get(at)).copied().unwrap_or_default()
            };
            let is_first = at % wide == 0;
            let left = if is_first { 0.0 } else { of(at.checked_sub(1)) };
            let corner = if is_first { 0.0 } else { of(at.checked_sub(wide + 1)) };
            let sum = own + left + of(at.checked_sub(wide)) - corner;
            if let Some(place) = self.sums.get_mut(at) {
                *place = if is_first { 0.0 } else { sum };
            }
        }
    }

    /// What lies left of and above a place of the grid, told in cells.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within the grid")]
    #[expect(clippy::cast_precision_loss, reason = "at most MOST cells")]
    fn sum(&self, grid: Grid, [x, y]: [f32; 2]) -> f32 {
        let (x, y) = (x.clamp(0.0, grid.across as f32), y.clamp(0.0, grid.down as f32));
        let (column, row) = (x as usize, y as usize);
        let (right, below) = (x - column as f32, y - row as f32);
        let at = |column: usize, row: usize| {
            let at = row.min(grid.down) * (grid.across + 1) + column.min(grid.across);
            self.sums.get(at).copied().unwrap_or_default()
        };
        let line = |row| at(column, row) * (1.0 - right) + at(column + 1, row) * right;
        line(row) * (1.0 - below) + line(row + 1) * below
    }

    /// The shade at every knot of the grid, and the cells between them where there is any.
    #[expect(clippy::cast_precision_loss, reason = "at most MOST cells")]
    fn blurred(&self, mesh: &mut Mesh, grid: Grid, cast: Cast) {
        let half = cast.soft / grid.cell / 2.0;
        let wide = grid.across + 1;
        let first = mesh.vertices.len();
        for row in 0..=grid.down {
            for column in 0..wide {
                let [x, y] = [column as f32, row as f32];
                let sum = |x: f32, y: f32| self.sum(grid, [x, y]);
                let own =
                    sum(x + half, y + half) - sum(x - half, y + half) - sum(x + half, y - half)
                        + sum(x - half, y - half);
                let share = own / (4.0 * half * half);
                let at = [grid.at[0] + x * grid.cell, grid.at[1] + y * grid.cell];
                mesh.vertex(at, faded(cast.colour, share));
            }
        }
        let is_there =
            |mesh: &Mesh, at: usize| mesh.vertices.get(at).is_some_and(|own| own.colour[3] > 0);
        for row in 0..grid.down {
            for column in 0..grid.across {
                let at = first + row * wide + column;
                let four = [at, at + 1, at + wide + 1, at + wide];
                if four.iter().any(|at| is_there(mesh, *at)) {
                    let [a, b, c, d] = four.map(|at| u32::try_from(at).unwrap_or(u32::MAX));
                    // The fold runs across the way the shade does at an outer corner.
                    if (row * 2 < grid.down) == (column * 2 < grid.across) {
                        mesh.quad(b, c, d, a);
                    } else {
                        mesh.quad(a, b, c, d);
                    }
                }
            }
        }
    }
}

/// The shade of a rectangle with round corners: even inside, clear `soft` pixels further out.
fn rounded(mesh: &mut Mesh, (min, max): ([f32; 2], [f32; 2]), corners: [f32; 4], cast: Cast) {
    let [wide, high] = sub(max, min);
    let least = wide.min(high);
    if !(wide.is_finite() && high.is_finite() && least > 0.0) {
        return;
    }
    // It cannot be softer than the form is wide, as in egui.
    let soft = cast.soft.min(least);
    let places = [
        (min, [1.0, 1.0], 2),
        ([max[0], min[1]], [-1.0, 1.0], 3),
        (max, [-1.0, -1.0], 0),
        ([min[0], max[1]], [1.0, -1.0], 1),
    ];
    let clear = faded(cast.colour, 0.0);
    let hub = mesh.vertex([min[0] + wide / 2.0, min[1] + high / 2.0], cast.colour);
    let (mut first, mut before): (Option<[u32; 2]>, Option<[u32; 2]>) = (None, None);
    let join = |mesh: &mut Mesh, from: [u32; 2], to: [u32; 2]| {
        mesh.triangle(hub, from[0], to[0]);
        mesh.quad(from[0], from[1], to[1], to[0]);
    };
    for ((corner, way, from), radius) in places.into_iter().zip(corners) {
        let inner = radius.clamp(0.0, (least - soft) / 2.0);
        let far = inner + soft / 2.0;
        let centre = [corner[0] + way[0] * far, corner[1] + way[1] * far];
        for at in quarter([0.0; 2], [inner + soft; 2], from) {
            let place = |by: f32| [centre[0] + at[0] * by, centre[1] + at[1] * by];
            let near = inner / (inner + soft);
            let pair = [mesh.vertex(place(near), cast.colour), mesh.vertex(place(1.0), clear)];
            if let Some(before) = before {
                join(mesh, before, pair);
            }
            first = first.or(Some(pair));
            before = Some(pair);
        }
    }
    if let (Some(before), Some(first)) = (before, first) {
        join(mesh, before, first);
    }
}
