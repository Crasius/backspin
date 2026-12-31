//! A form as convex pieces with a soft edge: what every ground of a surface is laid out on.
//!
//! - **The edge.** Around the form stands a band one pixel wide, half of it inside, over
//!   which it goes from covered to clear. What is thinner than a pixel keeps the band and is
//!   covered less instead, as a thin line of [`super::Mesh`] is.
//! - **The inside** of a convex form is one piece; of any other the triangles of its cut off ears.
//!   They have no corners but those of the edge's band, so nothing meets in the middle of a side
//!   and no pixel lies between two pieces.
//! - **A whole ring** comes as one line that runs around it, over to the other edge, and back: the
//!   way over is found, and has no soft edge.

use super::{along, is_zero, sub, unit};

/// Two points of an outline closer than this, in pixels, are one.
const SAME: f32 = 0.05;
/// How far a curve may lie beside its short lines, in pixels.
const OFF: f32 = 0.1;
/// A corner less round than this, in pixels, is a sharp one.
pub(super) const SHARP: f32 = 0.75;
/// The longest the edge's band reaches at a sharp corner, as a factor of its half width.
const REACH: f32 = 2.0;

/// A place on a form, and how much of the form covers it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Corner {
    pub pos: [f32; 2],
    pub cover: f32,
}

/// The convex pieces of one or more forms (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Body {
    pub corners: Vec<Corner>,
    /// The corners of the pieces, one piece after the other, and where each ends.
    around: Vec<u32>,
    ends: Vec<usize>,
    /// The outline being made, and where the hole in it begins.
    outline: Vec<[f32; 2]>,
    hole: Option<usize>,
    ears: Ears,
}

/// How far the soft band reaches into a form and out of it, and how much the inside covers.
#[derive(Clone, Copy)]
struct Soft {
    inside: f32,
    outside: f32,
    cover: f32,
}

/// The steps of a whole turn that look like a circle of this radius, in pixels.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped before")]
pub(super) fn steps(radius: f32, off: f32) -> u32 {
    let one = (1.0 - off / radius.max(off)).clamp(-1.0, 1.0).acos();
    (std::f32::consts::PI / one.max(1e-3)).ceil().clamp(12.0, 360.0) as u32
}

/// A quarter of an ellipse, from `from` quarters after the right on, the way a clock runs.
#[expect(clippy::cast_precision_loss, reason = "a few steps")]
pub(super) fn quarter(
    centre: [f32; 2],
    [wide, high]: [f32; 2],
    from: u8,
) -> impl DoubleEndedIterator<Item = [f32; 2]> {
    let count = steps(wide.max(high), OFF).div_ceil(4);
    (0..=count).map(move |step| {
        // The ends are said exactly: a straight side starts there.
        let (sin, cos) = match step {
            0 => (0.0, 1.0),
            step if step == count => (1.0, 0.0),
            step => (std::f32::consts::FRAC_PI_2 * step as f32 / count as f32).sin_cos(),
        };
        let [right, down] = match from % 4 {
            0 => [cos, sin],
            1 => [-sin, cos],
            2 => [-cos, -sin],
            _ => [sin, -cos],
        };
        [centre[0] + right * wide, centre[1] + down * high]
    })
}

impl Body {
    pub fn clear(&mut self) {
        self.corners.clear();
        self.around.clear();
        self.ends.clear();
        self.outline.clear();
        self.hole = None;
    }

    /// Its pieces, each as the corners around it.
    pub fn pieces(&self) -> impl Iterator<Item = &[u32]> {
        let starts = std::iter::once(0).chain(self.ends.iter().copied());
        starts.zip(&self.ends).filter_map(|(from, to)| self.around.get(from..*to))
    }

    /// Adds a point to the outline being made.
    pub fn point(&mut self, at: [f32; 2]) {
        let start = self.hole.unwrap_or(0);
        let last = self.outline.get(start..).and_then(<[_]>::last);
        let is_there = last.is_some_and(|last| is_same(*last, at));
        if !is_there && at.iter().all(|own| own.is_finite()) {
            self.outline.push(at);
        }
    }

    /// The points that follow are those of a hole in it, which runs the other way around.
    pub fn hole_begins(&mut self) {
        self.hole = Some(self.outline.len());
    }

    /// A rectangle with corners of these radii, from the left top one on.
    pub fn rect(&mut self, min: [f32; 2], max: [f32; 2], corners: [f32; 4]) {
        let [wide, high] = sub(max, min);
        let is_real = min.iter().chain(&max).all(|own| own.is_finite());
        if !(wide > 0.0 && high > 0.0 && is_real) {
            return;
        }
        round(min, max, corners, &mut |at| self.point(at));
        let thin = wide.min(high).min(1.0);
        let cover = wide.min(1.0) * high.min(1.0);
        self.finish(Soft { inside: thin / 2.0, outside: 1.0 - thin / 2.0, cover }, true);
    }

    pub fn circle(&mut self, centre: [f32; 2], radius: f32) {
        // `is_nan` is not seen either.
        if !(radius > 0.0 && radius.is_finite()) {
            return;
        }
        for from in 0..4 {
            for at in quarter(centre, [radius; 2], from) {
                self.point(at);
            }
        }
        let thin = (2.0 * radius).min(1.0);
        let soft = Soft { inside: thin / 2.0, outside: 1.0 - thin / 2.0, cover: thin * thin };
        self.finish(soft, true);
    }

    /// The area whose outline was made with [`Self::point`]; one may be bent inwards.
    pub fn area(&mut self) {
        self.area_as_thin_as(f32::INFINITY);
    }

    /// One whose thinnest part is this wide: there its soft edges come from both sides, and must not
    /// run into each other.
    pub fn area_as_thin_as(&mut self, least: f32) {
        if self.hole.is_none() {
            self.find_hole();
        }
        let loops = self.loops();
        let own: f32 = loops.iter().flatten().map(|own| twice(own)).sum::<f32>().abs() / 2.0;
        let long: f32 = loops.iter().flatten().map(|own| length(own)).sum();
        if own <= 0.0 || !own.is_finite() || long <= 0.0 {
            self.outline.clear();
            self.hole = None;
            return;
        }
        // What of a thin one lies inside covers less, so that as much is seen as there is of it.
        let inside = (own / long).min(0.5).min(least * 0.48);
        let cover = if inside < 0.5 { own / (long * (inside + 0.5) / 2.0) } else { 1.0 };
        let is_convex = self.hole.is_none() && super::walk::is_convex(&self.outline);
        self.finish(Soft { inside, outside: 0.5, cover: cover.min(1.0) }, is_convex);
    }

    /// The outline and the hole in it.
    fn loops(&self) -> [Option<&[[f32; 2]]>; 2] {
        match self.hole {
            None => [Some(&self.outline), None],
            Some(at) => [self.outline.get(..at), self.outline.get(at..)],
        }
    }

    /// Finds the way over to the other edge of a whole ring: a side that lies on the closing one.
    fn find_hole(&mut self) {
        let all = &self.outline;
        let (Some(first), Some(last)) = (all.first(), all.last()) else { return };
        let mut sides = all.iter().zip(all.iter().skip(1)).enumerate().skip(2);
        let over = sides.find(|(_, (from, to))| is_same(**from, *first) && is_same(**to, *last));
        if let Some((at, _)) = over {
            // Both edges have their first point twice.
            self.outline.pop();
            self.outline.remove(at);
            self.hole = Some(at);
        }
    }

    /// Lays the outline out in pieces and forgets it.
    fn finish(&mut self, soft: Soft, is_convex: bool) {
        for start in [Some(0), self.hole].into_iter().flatten() {
            // The end of a line that is closed is its start.
            let end = if start == 0 { self.hole } else { None }.unwrap_or(self.outline.len());
            let ends = self.outline.get(start).zip(self.outline.get(end.wrapping_sub(1)));
            if end > start + 1 && ends.is_some_and(|(first, last)| is_same(*first, *last)) {
                self.outline.remove(end - 1);
                if start == 0 {
                    self.hole = self.hole.map(|own| own - 1);
                }
            }
        }
        let hole = self.hole.take();
        let outer = hole.unwrap_or(self.outline.len());
        let turns: f32 = [self.outline.get(..outer), self.outline.get(outer..)]
            .iter()
            .flatten()
            .map(|own| twice(own))
            .sum();
        let winding = if turns >= 0.0 { 1.0 } else { -1.0 };
        self.ears.around.clear();
        if outer >= 3 {
            self.edge(0..outer, winding, soft);
        }
        if self.outline.len() >= outer + 3 {
            self.edge(outer..self.outline.len(), winding, soft);
        }
        self.outline.clear();
        if is_convex {
            self.around.extend_from_slice(&self.ears.around);
            self.ends.push(self.around.len());
        } else {
            self.ears.cut(&self.corners, winding, (&mut self.around, &mut self.ends));
        }
    }

    /// The soft band along a part of the outline; what lies inside it goes to the ears.
    fn edge(&mut self, part: std::ops::Range<usize>, winding: f32, soft: Soft) {
        let Some(points) = self.outline.get(part) else { return };
        let first = u32::try_from(self.corners.len()).unwrap_or(u32::MAX);
        let count = u32::try_from(points.len()).unwrap_or(0);
        let ends = (points.last().copied().unwrap_or_default(), points.first().copied());
        let before = std::iter::once(ends.0).chain(points.iter().copied());
        let after = points.iter().skip(1).copied().chain(ends.1);
        for ((before, here), after) in before.zip(points).zip(after) {
            let out = |side: [f32; 2]| [side[1] * winding, -side[0] * winding];
            let (one, two) = (out(unit(sub(*here, before))), out(unit(sub(after, *here))));
            let both = unit([one[0] + two[0], one[1] + two[1]]);
            let way = if is_zero(both) { one } else { both };
            let reach = 1.0 / (way[0] * one[0] + way[1] * one[1]).max(1.0 / REACH);
            let inner = along(*here, way, -soft.inside * reach);
            self.corners.push(Corner { pos: inner, cover: soft.cover });
            self.corners.push(Corner { pos: along(*here, way, soft.outside * reach), cover: 0.0 });
        }
        for at in 0..count {
            let (one, two) = (first + 2 * at, first + 2 * ((at + 1) % count));
            // In two, for a piece runs evenly from corner to corner only as a triangle.
            for three in [[one, one + 1, two + 1], [one, two + 1, two]] {
                self.around.extend(three);
                self.ends.push(self.around.len());
            }
        }
        let inner = (0..count).map(|at| first + 2 * at);
        let bridge = self.ears.around.first().copied();
        self.ears.around.extend(bridge);
        self.ears.around.extend(inner);
        // Over to the hole and back: both ends are there twice.
        self.ears.around.extend(bridge.map(|_| first));
    }
}

/// The outline of a rectangle, the way a clock runs from its left top corner on. The radii are none
/// larger than half of its smaller side.
pub(super) fn round(min: [f32; 2], max: [f32; 2], corners: [f32; 4], to: &mut dyn FnMut([f32; 2])) {
    let least = (max[0] - min[0]).min(max[1] - min[1]) / 2.0;
    let places = [(min, 2), ([max[0], min[1]], 3), (max, 0), ([min[0], max[1]], 1)];
    for ((corner, from), radius) in places.into_iter().zip(corners) {
        let radius = radius.min(least);
        if radius < SHARP {
            to(corner);
            continue;
        }
        let toward = |own: f32, min: f32| if own > min { own - radius } else { own + radius };
        let centre = [toward(corner[0], min[0]), toward(corner[1], min[1])];
        quarter(centre, [radius; 2], from).for_each(&mut *to);
    }
}

fn is_same(one: [f32; 2], two: [f32; 2]) -> bool {
    let [x, y] = sub(one, two);
    x.abs() < SAME && y.abs() < SAME
}

fn sides(points: &[[f32; 2]]) -> impl Iterator<Item = ([f32; 2], [f32; 2])> {
    points.iter().copied().zip(points.iter().skip(1).chain(points.first()).copied())
}

/// Twice the area within a closed line, less than nothing for one that runs against the clock.
fn twice(points: &[[f32; 2]]) -> f32 {
    // Around its first point: far from the corner of the page the products would lose the rest.
    let from = points.first().copied().unwrap_or_default();
    let around = |(one, two): ([f32; 2], [f32; 2])| {
        let (one, two) = (sub(one, from), sub(two, from));
        one[0] * two[1] - two[0] * one[1]
    };
    sides(points).map(around).sum()
}

fn length(points: &[[f32; 2]]) -> f32 {
    sides(points).map(|(one, two)| (two[0] - one[0]).hypot(two[1] - one[1])).sum()
}

/// Cuts a closed line into triangles, ear by ear.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ears {
    /// The corners in their order.
    around: Vec<u32>,
    /// For each of them the place of the one after it and before it that is still there.
    links: Vec<[usize; 2]>,
    /// Their places from left to right: what lies in an ear is among the ones between its ends.
    across: Vec<(f32, usize)>,
}

impl Ears {
    fn cut(
        &mut self,
        corners: &[Corner],
        winding: f32,
        (around, ends): (&mut Vec<u32>, &mut Vec<usize>),
    ) {
        let count = self.around.len();
        let own = &self.around;
        let pos = |at: usize| {
            let corner = own.get(at).and_then(|own| corners.get(usize::try_from(*own).ok()?));
            corner.map_or([0.0; 2], |own| own.pos)
        };
        self.links.clear();
        self.links.extend((0..count).map(|at| [(at + 1) % count, (at + count - 1) % count]));
        self.across.clear();
        self.across.extend((0..count).map(|at| (pos(at)[0], at)));
        self.across.sort_unstable_by(|one, two| one.0.total_cmp(&two.0));
        let turn = |a: usize, b: usize, c: usize| {
            let (into, out) = (sub(pos(b), pos(a)), sub(pos(c), pos(b)));
            (into[0] * out[1] - into[1] * out[0]) * winding
        };
        let (mut left, mut at, mut misses) = (count, 0, 0);
        while left > 2 {
            let Some([after, before]) = self.links.get(at).copied() else { return };
            let bend = turn(before, at, after);
            let is_ear = bend > 0.0 && {
                let three = [pos(before), pos(at), pos(after)];
                let lies_in = |other: usize| {
                    let Some([next, last]) = self.links.get(other).copied() else { return false };
                    // Taken away already, or bent outwards: then one beside it lies in there too.
                    if next == usize::MAX || turn(last, other, next) > 0.0 {
                        return false;
                    }
                    let here = pos(other);
                    !three.contains(&here)
                        && turn_at(three[0], three[1], here) * winding >= 0.0
                        && turn_at(three[1], three[2], here) * winding >= 0.0
                        && turn_at(three[2], three[0], here) * winding >= 0.0
                };
                let least = three.iter().fold(f32::INFINITY, |least, own| least.min(own[0]));
                let most = three.iter().fold(f32::NEG_INFINITY, |most, own| most.max(own[0]));
                let from = self.across.partition_point(|own| own.0 < least);
                let mut within =
                    self.across.iter().skip(from).take_while(|own| own.0 <= most).map(|own| own.1);
                !within.any(lies_in)
            };
            // One that crosses itself may have no ear: then what bends right is taken as it is.
            if !is_ear && misses < left {
                (at, misses) = (after, misses + 1);
                continue;
            }
            if bend > 0.0 {
                around.extend([before, at, after].iter().filter_map(|at| own.get(*at)));
                ends.push(around.len());
            }
            if let Some(link) = self.links.get_mut(before) {
                link[0] = after;
            }
            if let Some(link) = self.links.get_mut(after) {
                link[1] = before;
            }
            if let Some(link) = self.links.get_mut(at) {
                *link = [usize::MAX; 2];
            }
            // Not at the corner beside it: a fan of long thin ones would follow.
            at = self.links.get(after).map_or(after, |link| link[0]);
            (left, misses) = (left - 1, 0);
        }
    }
}

fn turn_at(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let (into, out) = (sub(b, a), sub(c, a));
    into[0] * out[1] - into[1] * out[0]
}
