//! The forms of a drawing's parts in points: curves as short lines, what lies in them, and which
//! pieces of a line are drawn.

use backspin_contract::drawing::{Outline, Step};

use crate::geometry::{Pos, Rect, Size};
use crate::paint::surface::{Form, Frame};

/// How far a short line may lie beside the curve it stands for, in points: a third of a pixel in a
/// picture of four pixels a point, where twice as much shows as corners.
const OFF: f32 = 0.07;
/// How far beside a ring without a width the pointer still finds it, in units of the drawing.
const ON_A_RING: f32 = 6.0;
/// The most short lines of one curve, and of one line with dashes.
const MOST: usize = 256;
const MOST_DASHES: usize = 2048;

/// A form, and the line along it.
#[derive(Clone, Debug)]
pub(crate) struct Traced {
    pub form: Form,
    pub around: Rect,
    /// One that ends where it began is closed.
    pub lines: Vec<Vec<Pos>>,
    /// How far from a line without an inside the pointer still finds it.
    reach: f32,
}

/// `outline` where `frame` puts it; `corners` are those of a rectangle, in points.
pub(crate) fn trace(outline: &Outline, frame: &Frame, corners: [f32; 4]) -> Traced {
    match outline {
        Outline::Rect { at, size } => {
            let rect = frame.room(*at, *size);
            let form = Form::Rect { rect, corners: fitting(corners, rect) };
            let line = closed(rounded(rect, fitting(corners, rect)));
            Traced { form, around: rect, lines: vec![line], reach: 0.0 }
        }
        Outline::Circle { at, radius } => {
            let (center, radius) = (frame.at(*at), radius * frame.scale);
            let form = Form::Circle { center, radius };
            let around = Rect::around(center, Size::square(2.0 * radius));
            let lines = vec![closed(arc(center, radius, 0.0, 360.0))];
            Traced { form, around, lines, reach: 0.0 }
        }
        Outline::Ring { at, inner, outer, from, to } => {
            let (center, [inner, outer]) =
                (frame.at(*at), [inner, outer].map(|own| own * frame.scale));
            let to = to.clamp(from - 360.0, from + 360.0);
            let is_whole = (to - from).abs() >= 359.99;
            let mut own = arc(center, outer, *from, to);
            // One without a width is a line: it has two ends, and a part of it is a part of its way.
            if (outer - inner).abs() < 1e-3 {
                let (around, reach) = (bounds(own.iter()), ON_A_RING * frame.scale);
                return Traced { form: Form::Open, around, lines: vec![own], reach };
            }
            if inner <= 0.0 {
                own.extend((!is_whole).then_some(center));
            } else {
                own.extend(arc(center, inner, to, *from));
            }
            areas(vec![own])
        }
        Outline::Polygon(points) => areas(vec![points.iter().map(|at| frame.at(*at)).collect()]),
        Outline::Path { steps, reach } => path(steps, reach * frame.scale, frame),
    }
}

fn areas(all: Vec<Vec<Pos>>) -> Traced {
    let around = bounds(all.iter().flatten());
    let lines = all.iter().cloned().map(closed).collect();
    Traced { form: Form::Areas(all), around, lines, reach: 0.0 }
}

fn path(steps: &[Step], reach: f32, frame: &Frame) -> Traced {
    let mut lines: Vec<Vec<Pos>> = Vec::new();
    let mut own: Vec<Pos> = Vec::new();
    let mut areas = Vec::new();
    for step in steps {
        let from = own.last().copied().unwrap_or(frame.at([0.0; 2]));
        match step {
            Step::Start(at) => {
                if own.len() > 1 {
                    lines.push(std::mem::take(&mut own));
                }
                own = vec![frame.at(*at)];
            }
            Step::Line(at) => own.push(frame.at(*at)),
            Step::Bend(pull, to) => {
                // The same curve with two points it is pulled to.
                let (pull, to) = (frame.at(*pull), frame.at(*to));
                let third = |end: Pos| {
                    let part = |end: f32, pull: f32| end + (pull - end) * 2.0 / 3.0;
                    Pos::new(part(end.x, pull.x), part(end.y, pull.y))
                };
                curve([from, third(from), third(to), to], &mut own);
            }
            Step::Curve(one, two, to) => {
                curve([from, frame.at(*one), frame.at(*two), frame.at(*to)], &mut own);
            }
            Step::Close => {
                if own.len() > 2 {
                    areas.push(own.clone());
                    lines.push(closed(std::mem::take(&mut own)));
                }
                own.clear();
            }
        }
    }
    if own.len() > 1 {
        lines.push(own);
    }
    let around = bounds(lines.iter().flatten());
    let form = if areas.is_empty() { Form::Open } else { Form::Areas(areas) };
    Traced { form, around, lines, reach }
}

/// Adds the points of a curve after its first one, as many as it needs to look like one.
fn curve([a, b, c, d]: [Pos; 4], to: &mut Vec<Pos>) {
    if to.is_empty() {
        to.push(a);
    }
    // How far it bends decides (Wang's formula for a curve of the third degree).
    let bend = |one: Pos, two: Pos, three: Pos| {
        (one.x - 2.0 * two.x + three.x).hypot(one.y - 2.0 * two.y + three.y)
    };
    let count = (0.75 * bend(a, b, c).max(bend(b, c, d)) / OFF).sqrt().ceil();
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "at most MOST")]
    let count = (count.max(1.0) as usize).min(MOST);
    #[expect(clippy::cast_precision_loss, reason = "a few hundred steps")]
    let parts = (1..=count).map(|at| at as f32 / count as f32);
    to.extend(parts.map(|part| {
        let left = 1.0 - part;
        let weights = [
            left * left * left,
            3.0 * left * left * part,
            3.0 * left * part * part,
            part * part * part,
        ];
        let sum = |own: [f32; 4]| own.iter().zip(weights).map(|(own, by)| own * by).sum::<f32>();
        Pos::new(sum([a.x, b.x, c.x, d.x]), sum([a.y, b.y, c.y, d.y]))
    }));
}

/// The points of a circle between two angles in degrees from the top, the way a clock runs or back.
fn arc(center: Pos, radius: f32, from: f32, to: f32) -> Vec<Pos> {
    let step = 2.0 * (1.0 - OFF / radius.max(OFF)).clamp(-1.0, 1.0).acos();
    let count = ((to - from).abs().to_radians() / step.max(0.02)).ceil();
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "at most MOST")]
    let count = (count.max(2.0) as usize).min(MOST);
    #[expect(clippy::cast_precision_loss, reason = "a few hundred steps")]
    let angles = (0..=count).map(|at| from + (to - from) * at as f32 / count as f32);
    angles
        .map(|angle| {
            // A whole turn ends exactly where it began.
            let (sin, cos) = angle.rem_euclid(360.0).to_radians().sin_cos();
            Pos::new(center.x + radius * sin, center.y - radius * cos)
        })
        .collect()
}

/// Corners no larger than what a side has room for.
pub(crate) fn fitting(corners: [f32; 4], rect: Rect) -> [f32; 4] {
    let most = rect.width().min(rect.height()) / 2.0;
    corners.map(|own| own.clamp(0.0, most.max(0.0)))
}

fn rounded(rect: Rect, [left_top, right_top, right_foot, left_foot]: [f32; 4]) -> Vec<Pos> {
    let Rect { min, max } = rect;
    let corners = [
        (Pos::new(min.x + left_top, min.y + left_top), left_top, 270.0),
        (Pos::new(max.x - right_top, min.y + right_top), right_top, 0.0),
        (Pos::new(max.x - right_foot, max.y - right_foot), right_foot, 90.0),
        (Pos::new(min.x + left_foot, max.y - left_foot), left_foot, 180.0),
    ];
    let mut all = Vec::new();
    for (center, radius, from) in corners {
        if radius > 0.0 {
            all.extend(arc(center, radius, from, from + 90.0));
        } else {
            all.push(center);
        }
    }
    all
}

fn closed(mut own: Vec<Pos>) -> Vec<Pos> {
    if own.first() != own.last() {
        own.extend(own.first().copied());
    }
    own
}

fn bounds<'a>(points: impl Iterator<Item = &'a Pos>) -> Rect {
    let whole = points.copied().map(|at| Rect::new(at, at)).reduce(|own, at| {
        Rect::new(
            Pos::new(own.min.x.min(at.min.x), own.min.y.min(at.min.y)),
            Pos::new(own.max.x.max(at.max.x), own.max.y.max(at.max.y)),
        )
    });
    whole.unwrap_or_default()
}

impl Traced {
    /// The box in which the pointer finds it: the one of a line without an inside reaches as far
    /// beside it as the pointer does, also where the line is straight and has no width itself.
    pub fn found_in(&self) -> Rect {
        let reach = if matches!(self.form, Form::Open) { self.reach.max(1.0) } else { 0.0 };
        self.around.shrink(-reach)
    }

    /// Whether the pointer at `at` is on it: in an area, or near enough to a line without one.
    pub fn holds(&self, at: Pos) -> bool {
        match &self.form {
            Form::Rect { rect, .. } => {
                rect.holds(at) && self.lines.iter().any(|own| is_in(own, at))
            }
            Form::Circle { center, radius } => (at.x - center.x).hypot(at.y - center.y) <= *radius,
            Form::Areas(all) => all.iter().any(|own| is_in(own, at)),
            Form::Open => {
                let near = |pair: &[Pos]| {
                    let [from, to] = pair else { return false };
                    beside(*from, *to, at) <= self.reach.max(1.0)
                };
                self.lines.iter().any(|own| own.windows(2).any(near))
            }
        }
    }
}

/// Whether a point lies in the area with these corners: a ray from it crosses its sides an odd
/// number of times.
fn is_in(corners: &[Pos], at: Pos) -> bool {
    let next = corners.iter().cycle().skip(1);
    let crosses = |(from, to): (&Pos, &Pos)| {
        (from.y > at.y) != (to.y > at.y)
            && at.x < (to.x - from.x) * (at.y - from.y) / (to.y - from.y) + from.x
    };
    corners.iter().zip(next).filter(|own| crosses(*own)).count() % 2 == 1
}

/// How far a point is from a piece of a line.
fn beside(from: Pos, to: Pos, at: Pos) -> f32 {
    let (x, y) = (to.x - from.x, to.y - from.y);
    let long = x.mul_add(x, y * y);
    let part = if long > 0.0 {
        ((at.x - from.x).mul_add(x, (at.y - from.y) * y) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (at.x - from.x - x * part).hypot(at.y - from.y - y * part)
}

/// The pieces of a line between two shares of its length, broken into dashes of so many points with
/// so many between them.
pub(crate) fn cut(line: &[Pos], [from, to]: [f32; 2], dashes: Option<[f32; 2]>) -> Vec<Vec<Pos>> {
    let is_whole = from <= 0.0 && to >= 1.0;
    let dashes = dashes.filter(|[on, off]| *on > 0.0 && *off > 0.0);
    if is_whole && dashes.is_none() {
        return vec![line.to_vec()];
    }
    let long: f32 = line.windows(2).map(length).sum();
    let (start, end) = (from.clamp(0.0, 1.0) * long, to.clamp(0.0, 1.0) * long);
    if end <= start {
        return Vec::new();
    }
    let Some([on, off]) = dashes else { return vec![piece(line, start, end)] };
    let step = (on + off).max((end - start) / DASHES);
    let mut all = Vec::new();
    let mut at = start;
    while at < end {
        all.push(piece(line, at, (at + on).min(end)));
        at += step;
    }
    all
}

#[expect(clippy::cast_precision_loss, reason = "a bound")]
const DASHES: f32 = MOST_DASHES as f32;

fn length(pair: &[Pos]) -> f32 {
    let [from, to] = pair else { return 0.0 };
    (to.x - from.x).hypot(to.y - from.y)
}

/// The points of a line between two lengths along it.
fn piece(line: &[Pos], start: f32, end: f32) -> Vec<Pos> {
    let mut own = Vec::new();
    let mut before = 0.0;
    for pair in line.windows(2) {
        let [from, to] = pair else { continue };
        let long = length(pair);
        let at = |along: f32| {
            let part = ((along - before) / long.max(f32::EPSILON)).clamp(0.0, 1.0);
            Pos::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part)
        };
        if before + long >= start && before <= end {
            if own.is_empty() {
                own.push(at(start));
            }
            own.push(at(end));
        }
        before += long;
    }
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame {
        rect: Rect::new(Pos::new(10.0, 10.0), Pos::new(210.0, 210.0)),
        size: [100.0, 100.0],
        across: 2.0,
        down: 2.0,
        scale: 2.0,
    };

    fn traced(own: &Outline) -> Traced {
        trace(own, &FRAME, [0.0; 4])
    }

    /// Regression: a ring without a width went around twice, there and back, so half of it looked
    /// whole.
    #[test]
    fn a_ring_without_a_width_is_a_line_with_two_ends() {
        let own = |to: f32| {
            let at = [50.0; 2];
            traced(&Outline::Ring { at, inner: 40.0, outer: 40.0, from: 0.0, to })
        };
        let half = own(180.0);
        assert_eq!((&half.form, half.lines.len()), (&Form::Open, 1));
        let line = half.lines.concat();
        let ends = line.first().zip(line.last());
        assert!(ends.is_some_and(|(a, b)| (a.x - b.x).abs() < 0.01 && b.y > a.y), "{ends:?}");
        assert!(own(360.0).holds(FRAME.at([10.0, 50.0])));
        assert!(!own(360.0).holds(FRAME.at([50.0, 50.0])));
    }

    #[test]
    fn the_pointer_finds_a_form_where_it_is_filled() {
        let cake = Outline::Ring { at: [50.0, 50.0], inner: 0.0, outer: 50.0, from: 0.0, to: 90.0 };
        let ring =
            Outline::Ring { at: [50.0, 50.0], inner: 30.0, outer: 50.0, from: 0.0, to: 360.0 };
        let bent = Outline::Polygon(vec![[0.0, 0.0], [100.0, 0.0], [50.0, 20.0], [50.0, 100.0]]);
        let start = Step::Start([0.0, 0.0]);
        let drop = vec![start, Step::Bend([100.0, 0.0], [100.0, 100.0]), Step::Close];
        let line = vec![start, Step::Line([100.0, 100.0])];
        let cases = [
            (cake.clone(), [70.0, 30.0], true),
            (cake, [30.0, 30.0], false),
            (ring.clone(), [50.0, 10.0], true),
            (ring, [50.0, 50.0], false),
            (bent.clone(), [50.0, 10.0], true),
            (bent, [80.0, 60.0], false),
            (Outline::Rect { at: [0.0, 0.0], size: [10.0, 10.0] }, [9.0, 1.0], true),
            (Outline::Path { steps: drop, reach: 0.0 }, [70.0, 40.0], true),
            (Outline::Path { steps: line.clone(), reach: 4.0 }, [50.0, 54.0], true),
            (Outline::Path { steps: line, reach: 4.0 }, [50.0, 60.0], false),
        ];
        for (own, at, expected) in cases {
            assert_eq!(traced(&own).holds(FRAME.at(at)), expected, "{own:?} at {at:?}");
        }
    }

    #[test]
    fn a_curve_lies_where_it_should_and_needs_few_points() {
        let steps =
            vec![Step::Start([0.0, 0.0]), Step::Curve([0.0, 100.0], [100.0, 100.0], [100.0, 0.0])];
        let own = traced(&Outline::Path { steps, reach: 0.0 });
        let line = own.lines.first().map(Vec::as_slice).unwrap_or_default();
        assert!((8..60).contains(&line.len()), "{}", line.len());
        // Its lowest point is three quarters of the way to what pulls it.
        assert!((own.around.max.y - (10.0 + 150.0)).abs() < 0.5, "{:?}", own.around);
    }

    #[test]
    fn a_line_is_cut_by_shares_and_into_dashes() {
        let line = [Pos::new(0.0, 0.0), Pos::new(60.0, 0.0), Pos::new(60.0, 40.0)];
        assert_eq!(cut(&line, [0.0, 1.0], None), [line.to_vec()]);
        let half = cut(&line, [0.5, 0.8], None);
        assert_eq!(half, [vec![Pos::new(50.0, 0.0), Pos::new(60.0, 0.0), Pos::new(60.0, 20.0)]]);
        assert_eq!(cut(&line, [0.0, 1.0], Some([10.0, 10.0])).len(), 5);
        assert_eq!(cut(&line, [0.4, 0.4], None), Vec::<Vec<Pos>>::new());
        assert!(cut(&line, [0.0, 1.0], Some([0.001, 0.001])).len() <= MOST_DASHES + 1);
    }

    #[test]
    fn corners_never_pass_the_middle_of_a_side() {
        let own = Outline::Rect { at: [0.0, 0.0], size: [10.0, 20.0] };
        let Form::Rect { corners, .. } = trace(&own, &FRAME, [99.0, 4.0, 0.0, 4.0]).form else {
            panic!("a rectangle stays one");
        };
        assert_eq!(corners, [10.0, 4.0, 0.0, 4.0]);
    }
}
