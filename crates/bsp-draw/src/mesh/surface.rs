//! A surface of the core ([`bsp_view::Surface`]) as triangles, for every painter alike: its shade,
//! its grounds from the bottom up, its line.
//!
//! Each ground is laid over the same pieces of the form (`body`), cut where its colours turn
//! (`ground`), so grounds that lie over each other have one edge. A picture is the painter's: it
//! gets the form in white and says itself what is in it ([`Pictured`]).
//!
//! A rectangle with sharp corners ends at whole pixels, as egui has its rectangles and pictures. Off them it
//! covered the last row of a picture under it by half, which stood there as a light line.

use backspin_contract::view::{Fit, Picture};
use bsp_view::{Along, Filled, Form, Pos, Rect, Rgba, Surface};

use super::body::{Body, SHARP, quarter, round};
use super::ground::{Ground, flat};
use super::shade::{Cast, Shades};
use super::{Mesh, sub, unit_to_byte};

/// A ground that is a picture: the painter has the pixels.
pub struct Pictured<'a> {
    pub picture: &'a Picture,
    /// The form in white, how strong in its alpha.
    pub mesh: Mesh,
    /// The box the picture stands in, in pixels.
    pub around: Rect,
    pub fit: Fit,
    /// The point of the picture that stays in view when it is cut, in shares of it.
    pub focus: [f32; 2],
}

impl Pictured<'_> {
    /// Which part of a picture of this size lies in [`Self::around`], as shares of the picture at
    /// its left top and right bottom. Beyond 0 to 1 there is nothing.
    pub fn shares(&self, size: [f32; 2]) -> [[f32; 2]; 2] {
        let room = [self.around.width(), self.around.height()];
        let [across, down] = [room[0] / size[0], room[1] / size[1]];
        let is_there = |own: f32| own.is_finite() && own > 0.0;
        if !(is_there(across) && is_there(down)) {
            return [[0.0; 2], [1.0; 2]];
        }
        let scale = match self.fit {
            Fit::Stretch => return [[0.0; 2], [1.0; 2]],
            Fit::Cover => across.max(down),
            Fit::Whole => across.min(down),
        };
        let shown = [across / scale, down / scale];
        let from = [0, 1].map(|axis| {
            let (shown, focus) = (shown[axis], self.focus[axis]);
            if shown < 1.0 {
                (focus - shown / 2.0).clamp(0.0, 1.0 - shown)
            } else {
                (1.0 - shown) / 2.0
            }
        });
        [from, [from[0] + shown[0], from[1] + shown[1]]]
    }
}

/// What a mesh lays a surface out with, kept for the next one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Works {
    body: Body,
    /// The line, where it is a form of its own.
    line: Body,
    ground: Ground,
    shades: Shades,
}

/// Lays `own` out in triangles, in pixels: a point of the core times `per_point`. Its shade first,
/// then its grounds from the bottom up, then its line. Edges are one pixel soft, as everywhere in
/// [`super`].
///
/// `shadow` is what the theme's shade is made of, black as strong as the theme has it; `between`
/// gets each ground that is a picture, with the triangles before it.
pub fn surface<'a>(
    mesh: &mut Mesh,
    own: &'a Surface,
    (per_point, shadow): (f32, Rgba),
    between: &mut dyn FnMut(&mut Mesh, Pictured<'a>),
) {
    let mut works = std::mem::take(&mut mesh.works);
    let px = |at: Pos| [at.x * per_point, at.y * per_point];
    works.body.clear();
    formed(&mut works.body, &own.form, per_point);
    if own.shade > 0.0 && !matches!(own.form, Form::Open) {
        let cast = Cast::new(own.shade, per_point, shadow);
        works.shades.lay(mesh, &own.form, per_point, cast);
    }
    let Rect { min, max } = own.around;
    let around = Rect::new(times(min, per_point), times(max, per_point));
    let size = around.size();
    let place = |at: [f32; 2]| [around.min.x + at[0] * size.x, around.min.y + at[1] * size.y];
    let (body, ground) = (&works.body, &mut works.ground);
    for fill in &own.fills {
        match fill {
            Filled::Color(colour) => flat(mesh, body, *colour),
            Filled::Along { angle, stops } => ground.along(mesh, body, (around, *angle), stops),
            Filled::Around { at, reach, stops } => {
                let reach = reach * size.x.max(size.y);
                ground.around(mesh, body, (place(*at), reach), stops);
            }
            Filled::Turning { at, stops } => ground.turning(mesh, body, place(*at), stops),
            Filled::Picture { picture, fit, focus, opacity } => {
                let mut form = Mesh::default();
                flat(&mut form, body, Rgba([255; 4]).faded(*opacity));
                if !form.indices.is_empty() {
                    let (fit, focus) = (*fit, *focus);
                    between(mesh, Pictured { picture, mesh: form, around, fit, focus });
                }
            }
        }
    }
    match &own.line {
        Some(Along::Sides { width, color }) if !color.is_clear() => {
            if let Form::Rect { rect, corners } = own.form {
                let corners = corners.map(|own| own * per_point);
                let width = width.map(|own| (own * per_point).max(0.0));
                let [min, max] = edges(rect, corners, per_point);
                let sides = Sides { min, max, corners, width };
                sides.lay(mesh, &mut works.line, *color);
            }
        }
        Some(Along::Lines { lines, width, is_round, color }) if !color.is_clear() => {
            let half = width * per_point / 2.0;
            for line in lines.iter().filter(|_| half > 0.0) {
                for at in line.iter().map(|at| px(*at)).filter(|at| is_real(*at)) {
                    mesh.node(at, half, color.0);
                }
                mesh.stroke(*is_round);
            }
        }
        _ => {}
    }
    mesh.works = works;
}

/// Goes dark from `min` down to `max`, to `strength` from 0 to 1 at the foot, all in pixels. It ends at whole
/// ones: a picture does, and lies under it.
pub fn veil(mesh: &mut Mesh, (min, max): ([f32; 2], [f32; 2]), round: f32, strength: f32) {
    // On the way down each stop takes the same share of the light that is left.
    const STOPS: u8 = 8;
    let clear = 1.0 - strength.clamp(0.0, 1.0);
    let stop = |number: u8| {
        let at = f32::from(number) / f32::from(STOPS);
        (at, Rgba([0, 0, 0, unit_to_byte(1.0 - clear.powf(at))]))
    };
    let [min, max] = [min, max].map(|[x, y]| Pos::new(x.round(), y.round()));
    let rect = Rect::new(min, max);
    let stops = (0..=STOPS).map(stop).collect();
    let own = Surface {
        form: Form::Rect { rect, corners: [round; 4] },
        around: rect,
        fills: vec![Filled::Along { angle: 90.0, stops }],
        line: None,
        shade: 0.0,
    };
    surface(mesh, &own, (1.0, Rgba([0; 4])), &mut |_, _| {});
}

fn times(at: Pos, by: f32) -> Pos {
    Pos::new(at.x * by, at.y * by)
}

fn is_real(at: [f32; 2]) -> bool {
    at.iter().all(|own| own.is_finite())
}

/// The left top and the right bottom of a rectangle in pixels: at whole ones where its `corners` are sharp
/// (module doc) and it is a pixel wide and high at least.
fn edges(rect: Rect, corners: [f32; 4], per_point: f32) -> [[f32; 2]; 2] {
    let own = [rect.min, rect.max].map(|at| [at.x * per_point, at.y * per_point]);
    let whole = own.map(|at| at.map(f32::round));
    let is_sharp = corners.iter().all(|own| *own < SHARP);
    let has_room = sub(whole[1], whole[0]).iter().all(|own| *own >= 1.0);
    if is_sharp && has_room { whole } else { own }
}

fn formed(body: &mut Body, form: &Form, per_point: f32) {
    let px = |at: &Pos| [at.x * per_point, at.y * per_point];
    match form {
        Form::Rect { rect, corners } => {
            let corners = corners.map(|own| own * per_point);
            let [min, max] = edges(*rect, corners, per_point);
            body.rect(min, max, corners);
        }
        Form::Circle { center, radius } => body.circle(px(center), radius * per_point),
        Form::Areas(areas) => {
            for area in areas {
                for at in area {
                    body.point(px(at));
                }
                body.area();
            }
        }
        Form::Open => {}
    }
}

/// The line inside the edges of a rectangle, in pixels: how thick at its top, right, bottom and
/// left.
struct Sides {
    min: [f32; 2],
    max: [f32; 2],
    corners: [f32; 4],
    width: [f32; 4],
}

impl Sides {
    fn lay(mut self, mesh: &mut Mesh, body: &mut Body, colour: Rgba) {
        let [wide, high] = sub(self.max, self.min);
        if !(wide > 0.0 && high > 0.0 && is_real(self.min) && is_real(self.max)) {
            return;
        }
        body.clear();
        // Two that would meet in the middle leave no inside.
        let [top, right, bottom, left] = self.width;
        if top + bottom >= high || left + right >= wide {
            body.rect(self.min, self.max, self.corners);
            return flat(mesh, body, colour);
        }
        let is_even = self.width.iter().all(|own| (own - top).abs() < 1e-3);
        let round_enough = |own: &f32| *own < SHARP || *own >= top / 2.0 + SHARP;
        if is_even && top > 0.0 && self.corners.iter().all(round_enough) {
            let half = top / 2.0;
            let (min, max) = (self.min.map(|own| own + half), self.max.map(|own| own - half));
            let corners = self.corners.map(|own| (own - half).max(0.0));
            round(min, max, corners, &mut |at| mesh.node(at, half, colour.0));
            let first = mesh.nodes.first().copied();
            mesh.nodes.extend(first);
            return mesh.stroke(false);
        }
        let least = wide.min(high) / 2.0;
        self.corners = self.corners.map(|own| if own < SHARP { 0.0 } else { own.min(least) });
        let is_there = |side: usize| self.width.get(side % 4).is_some_and(|own| *own > 0.0);
        let thinnest = self.width.iter().copied().filter(|own| *own > 0.0).fold(f32::MAX, f32::min);
        if (0..4).all(is_there) {
            for corner in 0..4 {
                self.corner(corner, false, &mut |at| body.point(at));
            }
            body.hole_begins();
            for corner in (0..4).rev() {
                self.corner(corner, true, &mut |at| body.point(at));
            }
            body.area_as_thin_as(thinnest);
        } else {
            // Sides beside each other are one form, which runs out at the corner of one that is not
            // there.
            for first in (0..4).filter(|side| is_there(*side) && !is_there(side + 3)) {
                let count = (0..4).take_while(|side| is_there(first + side)).count();
                for corner in first..=first + count {
                    self.corner(corner, false, &mut |at| body.point(at));
                }
                for corner in (first..=first + count).rev() {
                    self.corner(corner, true, &mut |at| body.point(at));
                }
                body.area_as_thin_as(thinnest);
            }
        }
        flat(mesh, body, colour);
    }

    /// The points of a corner, from the left top one on the way a clock runs, on the outer edge, or
    /// on the inner one and then the other way around.
    fn corner(&self, at: usize, is_inner: bool, to: &mut dyn FnMut([f32; 2])) {
        let [top, right, bottom, left] = self.width;
        let ([x0, y0], [x1, y1]) = (self.min, self.max);
        // Its place, the way inside, how thick the line is beside it and above or below it, and the
        // quarter it runs over.
        let (place, way, line, from) = match at % 4 {
            0 => ([x0, y0], [1.0, 1.0], [left, top], 2),
            1 => ([x1, y0], [-1.0, 1.0], [right, top], 3),
            2 => ([x1, y1], [-1.0, -1.0], [right, bottom], 0),
            _ => ([x0, y1], [1.0, -1.0], [left, bottom], 1),
        };
        let radius = self.corners.get(at % 4).copied().unwrap_or_default();
        let inside = |by: [f32; 2]| [place[0] + way[0] * by[0], place[1] + way[1] * by[1]];
        let line = if is_inner { line } else { [0.0; 2] };
        let left = line.map(|own| radius - own);
        if left[0] <= 0.0 || left[1] <= 0.0 {
            return to(inside(line));
        }
        let points = quarter(inside([radius; 2]), left, from);
        if is_inner { points.rev().for_each(to) } else { points.for_each(to) }
    }
}

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
