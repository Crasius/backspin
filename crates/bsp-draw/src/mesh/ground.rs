//! Lays a gradient over the pieces of a form ([`super::body`]).
//!
//! A triangle runs evenly from corner to corner, so a piece is cut wherever the gradient does not:
//!
//! - **Along** a way it is cut at each stop.
//! - **Around** a point the rings are lines of short pieces: a wedge between two rays, cut across
//!   at each stop. There are as many rays as the colours need to be right to a step of a byte.
//! - **Turning** around a point it is cut in wedges a few steps of a byte wide, and each of them
//!   across at a quarter of its length, and a quarter of that, for a wedge is no even run near its
//!   point.
//!
//! **No gaps.** Two pieces that meet are cut at the same places in the same order, each from the
//! same two ends, so both get the very same corner. On a ray the way to a ring is told along the
//! ray itself, not across the wedge, for the same reason.
//!
//! **One colour for all.** egui runs from corner to corner in colours multiplied with their alpha,
//! an export in plain ones. The two agree where the alpha or the colour stays as it is, so a run
//! that changes both is cut in short ones, and an end that is clear takes the colour of the other.

use std::f32::consts::TAU;

use bsp_view::{Rect, Rgba};

use super::body::{Body, Corner, steps};
use super::{Mesh, along, sub};

/// The least and the most rays around a point.
const RAYS: (u32, u32) = (24, 160);
/// How far a ring's short lines may lie inside it where the colour jumps, in pixels.
const OFF: f32 = 0.3;
/// How many steps of a byte a wedge of a turning ground may run over.
const STEPS: f32 = 4.5;
/// The most wedges of one stretch between two stops.
const WEDGES: u32 = 90;
/// The widest wedge, in turns.
const WIDEST: f32 = 1.0 / 12.0;
/// A wedge is cut across at this share of its length, and at this share of that.
const NEARER: f32 = 0.25;
/// Nearer to the point than this, in pixels, it is not.
const NEAR: f32 = 2.0;
/// How far the two ways to run may be apart in one run that changes its colour and its alpha, in
/// steps of a byte.
const APART: f32 = 1.5;

/// A run of colour between two places of a gradient. The first one of a gradient comes from
/// nowhere and the last one goes on for ever.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    from: f32,
    to: f32,
    colours: [Rgba; 2],
}

impl Run {
    fn at(&self, at: f32) -> Rgba {
        let [from, to] = self.colours;
        if from == to {
            return from;
        }
        from.toward(to, ((at - self.from) / (self.to - self.from)).clamp(0.0, 1.0))
    }

    const fn is_clear(&self) -> bool {
        self.colours[0].is_clear() && self.colours[1].is_clear()
    }

    /// The largest step of one of its colours, in steps of a byte.
    fn change(&self) -> f32 {
        let [Rgba(from), Rgba(to)] = self.colours;
        f32::from(from.iter().zip(to).map(|(own, to)| own.abs_diff(to)).max().unwrap_or(0))
    }

    /// How far it runs until its colour is another, by a step of a byte.
    fn step(&self) -> f32 {
        if self.change() > 0.0 { (self.to - self.from) / self.change() } else { f32::INFINITY }
    }
}

/// A wedge between two rays from a point, the second one further the way a clock runs.
#[derive(Clone, Copy)]
struct Wedge {
    point: [f32; 2],
    rays: [[f32; 2]; 2],
    /// The ray in its middle, as long as makes a point on the others as far as it is on theirs.
    middle: [f32; 2],
}

fn dot(one: [f32; 2], two: [f32; 2]) -> f32 {
    one[0] * two[0] + one[1] * two[1]
}

/// More than nothing where `at` lies further the way a clock runs than the ray.
fn past(ray: [f32; 2], at: [f32; 2]) -> f32 {
    ray[0] * at[1] - ray[1] * at[0]
}

/// The way from a point at this share of a turn, from the top on. The quarters are exact.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "at most a turn")]
fn ray(turn: f32) -> [f32; 2] {
    let quarter = (turn * 4.0).round();
    if (turn * 4.0 - quarter).abs() < 1e-6 {
        return match quarter.rem_euclid(4.0) as u8 {
            0 => [0.0, -1.0],
            1 => [1.0, 0.0],
            2 => [0.0, 1.0],
            _ => [-1.0, 0.0],
        };
    }
    let (sin, cos) = (turn * TAU).sin_cos();
    [sin, -cos]
}

impl Wedge {
    fn new(point: [f32; 2], from: f32, to: f32) -> Self {
        let long = ((to - from) * TAU / 2.0).cos().max(0.1);
        let middle = ray(f32::midpoint(from, to)).map(|own| own / long);
        Self { point, rays: [ray(from), ray(to)], middle }
    }

    /// How far from its point the ring `at` lies on is, a ring being a straight line in the wedge.
    fn far(&self, at: [f32; 2]) -> f32 {
        let at = sub(at, self.point);
        let is_on = |ray: [f32; 2]| past(ray, at).abs() < 0.01 && dot(ray, at) >= 0.0;
        let [from, to] = self.rays;
        let along = if is_on(from) {
            from
        } else if is_on(to) {
            to
        } else {
            self.middle
        };
        dot(at, along)
    }

    /// How far `at` lies between its two rays.
    fn between(&self, at: [f32; 2]) -> f32 {
        let at = sub(at, self.point);
        let angle = |ray| past(ray, at).atan2(dot(ray, at)).abs();
        let [own, rest] = self.rays.map(angle);
        if own + rest > 0.0 && dot(at, at) > 1e-4 { own / (own + rest) } else { 0.5 }
    }
}

/// Gradients on their way into a mesh, with the room they are cut in.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Ground {
    runs: Vec<Run>,
    /// What of a piece is still to be laid out, and what was cut off it last.
    rest: Vec<Corner>,
    near: Vec<Corner>,
    spare: Vec<Corner>,
    /// The same of a wedge.
    wedge: Vec<Corner>,
    ring: Vec<Corner>,
}

/// Cuts `piece` in what lies before a line and what lies behind it.
fn split(
    piece: &[Corner],
    behind: impl Fn([f32; 2]) -> f32,
    (before, after): (&mut Vec<Corner>, &mut Vec<Corner>),
) {
    before.clear();
    after.clear();
    let next = piece.iter().skip(1).chain(piece.first());
    for (one, two) in piece.iter().zip(next) {
        let (own, other) = (behind(one.pos), behind(two.pos));
        if own <= 0.0 {
            before.push(*one);
        }
        if own >= 0.0 {
            after.push(*one);
        }
        if (own < 0.0 && other > 0.0) || (own > 0.0 && other < 0.0) {
            // From the same end whichever way the side runs (module doc, No gaps).
            let is_turned = (two.pos[0], two.pos[1]) < (one.pos[0], one.pos[1]);
            let (from, to) =
                if is_turned { ((two, other), (one, own)) } else { ((one, own), (two, other)) };
            let part = from.1 / (from.1 - to.1);
            let corner = Corner {
                pos: along(from.0.pos, sub(to.0.pos, from.0.pos), part),
                cover: from.0.cover + (to.0.cover - from.0.cover) * part,
            };
            before.push(corner);
            after.push(corner);
        }
    }
    for own in [before, after] {
        if own.len() < 3 {
            own.clear();
        }
    }
}

/// A convex piece as triangles, each corner in its colour.
fn lay(mesh: &mut Mesh, piece: &[Corner], colour: impl Fn([f32; 2]) -> Rgba) {
    let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    for corner in piece {
        let Rgba(own) = colour(corner.pos).faded(corner.cover);
        mesh.vertex(corner.pos, own);
    }
    for at in 2..u32::try_from(piece.len()).unwrap_or(0) {
        mesh.triangle(first, first + at - 1, first + at);
    }
}

/// All of a form in one colour.
pub(super) fn flat(mesh: &mut Mesh, body: &Body, colour: Rgba) {
    if colour.is_clear() {
        return;
    }
    let first = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    for corner in &body.corners {
        let Rgba(own) = colour.faded(corner.cover);
        mesh.vertex(corner.pos, own);
    }
    for piece in body.pieces() {
        let Some((hub, rest)) = piece.split_first() else { continue };
        for (one, two) in rest.iter().zip(rest.iter().skip(1)) {
            mesh.triangle(first + hub, first + one, first + two);
        }
    }
}

/// The corner of `body` that is farthest from a point.
fn farthest(body: &Body, point: [f32; 2]) -> f32 {
    let far = body.corners.iter().map(|own| sub(own.pos, point));
    far.map(|own| own[0].hypot(own[1])).fold(0.0, f32::max)
}

impl Ground {
    /// Takes the stops of a gradient; `false` where they make none, and then all is done.
    fn take(&mut self, mesh: &mut Mesh, body: &Body, stops: &[(f32, Rgba)]) -> bool {
        self.runs.clear();
        let mut before: Option<(f32, Rgba)> = None;
        for &(at, colour) in stops.iter().filter(|own| own.0.is_finite()) {
            // One that is said to stand before the last one stands where that does.
            let at = before.map_or(at, |(last, _)| at.max(last));
            let from = before.map_or(f32::NEG_INFINITY, |own| own.0);
            if at > from {
                let start = before.map_or(colour, |own| own.1);
                self.run(Run { from, to: at, colours: [start, colour] });
            }
            before = Some((at, colour));
        }
        let Some((from, colour)) = before else { return false };
        self.run(Run { from, to: f32::INFINITY, colours: [colour; 2] });
        if self.runs.iter().all(|own| own.colours == [colour; 2]) {
            flat(mesh, body, colour);
            return false;
        }
        true
    }

    /// Adds a run, in pieces where it changes in colour and alpha at once (module doc).
    fn run(&mut self, mut own: Run) {
        let [Rgba([r0, g0, b0, a0]), Rgba([r1, g1, b1, a1])] = own.colours;
        if a0 == 0 {
            own.colours[0] = Rgba([r1, g1, b1, 0]);
        } else if a1 == 0 {
            own.colours[1] = Rgba([r0, g0, b0, 0]);
        }
        let colour = r0.abs_diff(r1).max(g0.abs_diff(g1)).max(b0.abs_diff(b1));
        let both = f32::from(a0.abs_diff(a1)) * f32::from(colour) / (255.0 * 255.0);
        let is_even = a0 == a1 || a0 == 0 || a1 == 0;
        // In the middle of a run they are a quarter of both changes apart, and with the square of
        // the pieces less.
        let count = if is_even { 1.0 } else { (both * 255.0 / 4.0 / APART).sqrt().ceil().max(1.0) };
        let (whole, mut from, mut at) = (own, (own.from, own.colours[0]), 1.0);
        while at < count {
            let share = at / count;
            let place = whole.from + (whole.to - whole.from) * share;
            let to = (place, whole.colours[0].toward(whole.colours[1], share));
            self.runs.push(Run { from: from.0, to: to.0, colours: [from.1, to.1] });
            (from, at) = (to, at + 1.0);
        }
        self.runs.push(Run { from: from.0, to: whole.to, colours: [from.1, whole.colours[1]] });
    }

    /// From one side of the box around a form to the other.
    pub fn along(
        &mut self,
        mesh: &mut Mesh,
        body: &Body,
        (around, angle): (Rect, f32),
        stops: &[(f32, Rgba)],
    ) {
        if !self.take(mesh, body, stops) {
            return;
        }
        let (centre, size) = (around.center(), around.size());
        let way = ray((angle / 360.0 + 0.25).rem_euclid(1.0));
        let long = (size.x * way[0]).abs() + (size.y * way[1]).abs();
        let way = way.map(|own| own / long.max(f32::EPSILON));
        let centre = [centre.x, centre.y];
        let at = |pos: [f32; 2]| dot(sub(pos, centre), way) + 0.5;
        for piece in body.pieces() {
            piece_of(body, piece, &mut self.rest);
            for run in &self.runs {
                if self.rest.is_empty() {
                    break;
                }
                split(&self.rest, |pos| at(pos) - run.to, (&mut self.near, &mut self.spare));
                std::mem::swap(&mut self.rest, &mut self.spare);
                if !run.is_clear() {
                    lay(mesh, &self.near, |pos| run.at(at(pos)));
                }
            }
        }
    }

    /// How many rays make its rings look round, for a form that goes this far from the point.
    fn rays(&self, reach: f32, farthest: f32) -> u32 {
        let rings = self.runs.iter().zip(self.runs.iter().skip(1));
        let needs = rings.filter(|(own, _)| own.to * reach < farthest).map(|(own, next)| {
            // Where the colour goes on evenly a ring may lie beside its place by as much as is one
            // step of a byte; where it jumps it is seen.
            let is_even = own.colours[1] == next.colours[0]
                || (own.colours[1].is_clear() && next.colours[0].is_clear());
            let step = if is_even { own.step().min(next.step()) * reach } else { 0.0 };
            // What lies beyond the ring is round too, and larger.
            let radius = if next.change() > 0.0 { next.to.min(farthest / reach) } else { own.to };
            steps(radius * reach, step.clamp(OFF, 8.0))
        });
        needs.max().unwrap_or(0).clamp(RAYS.0, RAYS.1).next_multiple_of(4)
    }

    /// From a point outwards, `reach` pixels far.
    pub fn around(
        &mut self,
        mesh: &mut Mesh,
        body: &Body,
        (point, reach): ([f32; 2], f32),
        stops: &[(f32, Rgba)],
    ) {
        if !self.take(mesh, body, stops) {
            return;
        }
        // `is_nan` is no reach either: all of it lies beyond the last stop.
        if !(reach > 0.0 && reach.is_finite()) {
            let colour = self.runs.last().map_or(Rgba::CLEAR, |own| own.colours[1]);
            return flat(mesh, body, colour);
        }
        let count = self.rays(reach, farthest(body, point));
        #[expect(clippy::cast_precision_loss, reason = "at most RAYS")]
        let turn = |at: u32| at as f32 / count as f32;
        for piece in body.pieces() {
            for half in 0..2 {
                self.half(body, piece, (point, half));
                let end = (half + 1) * count / 2;
                for at in half * count / 2..end {
                    let wedge = Wedge::new(point, turn(at), turn(at + 1));
                    if !self.next(&wedge, at + 1 == end) {
                        break;
                    }
                    self.rings(mesh, &wedge, reach);
                }
            }
        }
    }

    /// Lays a wedge out ring by ring.
    fn rings(&mut self, mesh: &mut Mesh, wedge: &Wedge, reach: f32) {
        let far = |pos| wedge.far(pos) / reach;
        for run in &self.runs {
            if self.wedge.is_empty() {
                break;
            }
            split(&self.wedge, |pos| far(pos) - run.to, (&mut self.ring, &mut self.spare));
            std::mem::swap(&mut self.wedge, &mut self.spare);
            if !run.is_clear() {
                lay(mesh, &self.ring, |pos| run.at(far(pos)));
            }
        }
    }

    /// The way a clock runs around a point, from the top.
    pub fn turning(
        &mut self,
        mesh: &mut Mesh,
        body: &Body,
        point: [f32; 2],
        stops: &[(f32, Rgba)],
    ) {
        if !self.take(mesh, body, stops) {
            return;
        }
        let farthest = farthest(body, point);
        let runs = std::mem::take(&mut self.runs);
        for piece in body.pieces() {
            for (half, start) in [(0, 0.0), (1, 0.5)] {
                self.half(body, piece, (point, half));
                for run in &runs {
                    // The part of it in this half.
                    let (from, to) = (run.from.max(start), run.to.min(start + 0.5));
                    if from < to {
                        let own = Run { from, to, colours: [run.at(from), run.at(to)] };
                        self.wedges(mesh, (point, farthest), own, to >= start + 0.5);
                    }
                }
            }
        }
        self.runs = runs;
    }

    /// Lays one run of a turning ground out, and with the last one all that is left.
    fn wedges(
        &mut self,
        mesh: &mut Mesh,
        (point, farthest): ([f32; 2], f32),
        run: Run,
        is_last: bool,
    ) {
        let wide = ((run.to - run.from) / WIDEST).ceil();
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few")]
        let count = ((run.change() / STEPS).ceil().max(wide).max(1.0) as u32).min(WEDGES);
        #[expect(clippy::cast_precision_loss, reason = "at most WEDGES")]
        let place = |at: u32| run.from + (run.to - run.from) * at as f32 / count as f32;
        for at in 1..=count {
            let (from, to) = (place(at - 1), if at < count { place(at) } else { run.to });
            let wedge = Wedge::new(point, from, to);
            if !self.next(&wedge, is_last && at == count) {
                return;
            }
            if run.is_clear() || self.wedge.is_empty() {
                continue;
            }
            let own = Run { from: 0.0, to: 1.0, colours: [run.at(from), run.at(to)] };
            let mut ring = farthest * NEARER;
            while own.change() > 0.0 && ring > NEAR && !self.wedge.is_empty() {
                let two = (&mut self.spare, &mut self.ring);
                split(&self.wedge, |pos| wedge.far(pos) - ring, two);
                std::mem::swap(&mut self.wedge, &mut self.spare);
                lay(mesh, &self.ring, |pos| own.at(wedge.between(pos)));
                ring *= NEARER;
            }
            lay(mesh, &self.wedge, |pos| own.at(wedge.between(pos)));
        }
    }

    /// Begins with the half of `piece` right of a point, or with the one left of it.
    fn half(&mut self, body: &Body, piece: &[u32], (point, half): ([f32; 2], u32)) {
        piece_of(body, piece, &mut self.wedge);
        let (near, rest) = (&mut self.near, &mut self.rest);
        let two = if half == 0 { (near, rest) } else { (rest, near) };
        split(&self.wedge, |pos| pos[0] - point[0], two);
    }

    /// Cuts the next wedge off what is left; `false` when nothing was.
    fn next(&mut self, wedge: &Wedge, is_last: bool) -> bool {
        if self.rest.is_empty() {
            return false;
        }
        if is_last {
            std::mem::swap(&mut self.wedge, &mut self.rest);
            self.rest.clear();
            return true;
        }
        let behind = |pos| past(wedge.rays[1], sub(pos, wedge.point));
        split(&self.rest, behind, (&mut self.wedge, &mut self.spare));
        std::mem::swap(&mut self.rest, &mut self.spare);
        true
    }
}

fn piece_of(body: &Body, piece: &[u32], to: &mut Vec<Corner>) {
    to.clear();
    let corner = |own: &u32| usize::try_from(*own).ok().and_then(|own| body.corners.get(own));
    to.extend(piece.iter().filter_map(corner));
}
