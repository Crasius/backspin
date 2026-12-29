//! A line as thick everywhere, with corners and ends as a pen makes them.
//!
//! It is one band of rows across the line, as a ribbon of [`super::Mesh`] is, so where it is seen
//! through nothing lies over itself. A corner is pointed, as far as that looks like one, and round
//! where the line's ends are; its ends are as soft as its sides.

use super::body::steps;
use super::{Mesh, Node, along, faded, is_zero, sub, unit};

/// How far a round end may lie beside its short lines, in pixels.
const OFF: f32 = 0.1;
/// The longest a point reaches, as a factor of the line's half width, as in SVG; a sharper corner is
/// cut off.
const POINT: f32 = 4.0;
/// A corner of a round line that turns less than this (the cosine of the angle) needs no arc.
const BARELY: f32 = 0.9;

/// The pen: how far from the line's middle it is all there, and where it ends.
#[derive(Clone, Copy)]
struct Pen {
    solid: f32,
    end: f32,
    /// The colour where it is all there.
    colour: [u8; 4],
    is_round: bool,
}

/// The rows laid out so far: the first one, to come back to, and the last.
#[derive(Clone, Copy, Default)]
struct Rows {
    first: Option<[u32; 4]>,
    last: Option<[u32; 4]>,
}

/// A side of a row: which way it lies from the middle, and how much further than the line is wide.
type Side = ([f32; 2], f32);

fn times(way: [f32; 2], by: f32) -> [f32; 2] {
    way.map(|own| own * by)
}

/// Right of the way a line runs, where down is more.
fn beside(way: [f32; 2]) -> [f32; 2] {
    [-way[1], way[0]]
}

#[expect(clippy::multiple_inherent_impl, reason = "a pen's line stands in a file of its own")]
impl Mesh {
    /// Lays the nodes out as one line and forgets them. One that ends where it began is closed; one
    /// that is only a point is a dot where the line is round.
    pub(super) fn stroke(&mut self, is_round: bool) {
        let mut nodes = std::mem::take(&mut self.nodes);
        let ends = nodes.first().zip(nodes.last()).map(|(one, two)| sub(one.pos, two.pos));
        let meets = ends.is_some_and(|own| own[0].hypot(own[1]) < 0.05);
        let is_closed = meets && nodes.len() > 3;
        if is_closed {
            nodes.pop();
        }
        match nodes.as_slice() {
            [] => {}
            [dot] => {
                if is_round {
                    let (centre, radius) = (dot.pos, dot.half);
                    let colour = faded(dot.colour, (2.0 * radius).min(1.0));
                    nodes.clear();
                    self.nodes = nodes;
                    return self.disc(centre, radius.max(0.5), colour);
                }
            }
            line => self.line(line, is_closed, is_round),
        }
        nodes.clear();
        self.nodes = nodes;
    }

    fn line(&mut self, nodes: &[Node], is_closed: bool, is_round: bool) {
        let Some(Node { half, colour, .. }) = nodes.first().copied() else { return };
        let count = nodes.len();
        // One of less than a pixel keeps its soft edge and is fainter.
        let mut cover = (2.0 * half).min(1.0);
        let place = |at: usize| nodes.get(at % count).map_or([0.0; 2], |own| own.pos);
        if count == 2 {
            let [x, y] = sub(place(1), place(0));
            cover *= if is_round { 1.0 } else { x.hypot(y).min(1.0) };
        }
        let pen = Pen {
            solid: (half - 0.5).max(0.0),
            end: half.max(0.5) + 0.5,
            colour: faded(colour, cover),
            is_round,
        };
        let mut rows = Rows::default();
        for at in 0..count {
            let here = place(at);
            let before = (at > 0 || is_closed).then(|| sub(here, place(at + count - 1)));
            let after = (at + 1 < count || is_closed).then(|| sub(place(at + 1), here));
            match (before, after) {
                (Some(before), Some(after)) => self.bend(pen, &mut rows, here, (before, after)),
                (None, Some(way)) => self.start(pen, &mut rows, here, way),
                (Some(way), None) => self.end(pen, &mut rows, here, way),
                (None, None) => {}
            }
        }
        if is_closed && let (Some(last), Some(first)) = (rows.last, rows.first) {
            self.join(last, first);
        }
    }

    /// Adds a row and the band between it and the one before.
    fn row(&mut self, rows: &mut Rows, places: [[f32; 2]; 4], colour: [u8; 4]) {
        let clear = faded(colour, 0.0);
        let [one, two, three, four] = places;
        let row = [
            self.vertex(one, clear),
            self.vertex(two, colour),
            self.vertex(three, colour),
            self.vertex(four, clear),
        ];
        if let Some(last) = rows.last {
            self.join(last, row);
        }
        rows.first = rows.first.or(Some(row));
        rows.last = Some(row);
    }

    /// A row at `here` whose sides lie left and right of the way the line runs.
    fn slice(&mut self, pen: Pen, rows: &mut Rows, here: [f32; 2], [left, right]: [Side; 2]) {
        let places = [
            along(here, left.0, pen.end * left.1),
            along(here, left.0, pen.solid * left.1),
            along(here, right.0, pen.solid * right.1),
            along(here, right.0, pen.end * right.1),
        ];
        self.row(rows, places, pen.colour);
    }

    fn start(&mut self, pen: Pen, rows: &mut Rows, here: [f32; 2], way: [f32; 2]) {
        self.cap(pen, rows, (here, way), true);
    }

    fn end(&mut self, pen: Pen, rows: &mut Rows, here: [f32; 2], way: [f32; 2]) {
        self.cap(pen, rows, (here, way), false);
    }

    /// The end of a line at `here`, or its start, which lies the other way.
    fn cap(
        &mut self,
        pen: Pen,
        rows: &mut Rows,
        (here, way): ([f32; 2], [f32; 2]),
        is_start: bool,
    ) {
        let long = way[0].hypot(way[1]);
        let way = unit(way);
        let (out, right) = (if is_start { times(way, -1.0) } else { way }, beside(way));
        // From the line to its tip, or back.
        let count = if pen.is_round { steps(pen.end, OFF).div_ceil(4).max(3) } else { 1 };
        for step in 0..=count {
            let step = if is_start { count - step } else { step };
            if pen.is_round {
                #[expect(clippy::cast_precision_loss, reason = "a few steps")]
                let turn = std::f32::consts::FRAC_PI_2 * step as f32 / count as f32;
                let (sin, cos) = turn.sin_cos();
                let at = |far: f32, side: f32| {
                    along(along(here, out, far * sin), right, far * cos * side)
                };
                let places =
                    [at(pen.end, -1.0), at(pen.solid, -1.0), at(pen.solid, 1.0), at(pen.end, 1.0)];
                self.row(rows, places, pen.colour);
            } else {
                let is_tip = step == count;
                let far = if is_tip { 0.5 } else { -(long / 2.0).min(0.5) };
                let colour = if is_tip { faded(pen.colour, 0.0) } else { pen.colour };
                let sides = [(times(right, -1.0), 1.0), (right, 1.0)];
                self.slice(Pen { colour, ..pen }, rows, along(here, out, far), sides);
            }
        }
    }

    /// Where the line goes on another way.
    fn bend(
        &mut self,
        pen: Pen,
        rows: &mut Rows,
        here: [f32; 2],
        (before, after): ([f32; 2], [f32; 2]),
    ) {
        let short = before[0].hypot(before[1]).min(after[0].hypot(after[1]));
        let (before, after) = (unit(before), unit(after));
        let turn = before[0] * after[1] - before[1] * after[0];
        let even = before[0] * after[0] + before[1] * after[1];
        let (from, to) = (beside(before), beside(after));
        let both = unit([from[0] + to[0], from[1] + to[1]]);
        let (middle, reach) = if is_zero(both) {
            (from, f32::INFINITY)
        } else {
            (both, 1.0 / (both[0] * from[0] + both[1] * from[1]).max(1e-3))
        };
        // On the inner side the two pieces meet, but not further back than the shorter one goes;
        // where the line turns straight back they never do.
        let inner = if reach.is_finite() { reach.min(1.0_f32.hypot(short / pen.end)) } else { 1.0 };
        let is_right = turn > 0.0;
        let is_cut = if pen.is_round { even < BARELY } else { reach > POINT };
        if !is_cut {
            let (left, right) = if is_right { (reach, inner) } else { (inner, reach) };
            return self.slice(pen, rows, here, [(times(middle, -1.0), left), (middle, right)]);
        }
        let angle = turn.atan2(even);
        // An arc as fine as a round end's.
        let all = if pen.is_round { steps(pen.end, OFF) } else { 1 };
        let turned = |step: u32| f64::from(step) * std::f64::consts::TAU / f64::from(all);
        let arc = (1..=all).find(|step| turned(*step) >= f64::from(angle.abs()));
        let count = arc.unwrap_or(1);
        for step in 0..=count {
            #[expect(clippy::cast_precision_loss, reason = "a few steps")]
            let (sin, cos) = (angle * step as f32 / count as f32).sin_cos();
            let outer = match step {
                0 => from,
                step if step == count => to,
                _ => [from[0] * cos - from[1] * sin, from[0] * sin + from[1] * cos],
            };
            let sides = if is_right {
                [(times(outer, -1.0), 1.0), (middle, inner)]
            } else {
                [(times(middle, -1.0), inner), (outer, 1.0)]
            };
            self.slice(pen, rows, here, sides);
        }
    }
}
