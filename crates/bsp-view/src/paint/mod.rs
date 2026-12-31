//! A paint of the contract as it is seen in this frame, and what lies between two of them.

pub(crate) mod outline;
pub(crate) mod surface;

use backspin_contract::drawing::Color;
use backspin_contract::view::{
    Around, Corners, Cursor, Edge, Fill, Paint, Shade, Sides, State, Stop,
};

use crate::geometry::{Pos, Rect};
use crate::paint::surface::{Along, Filled, Form, Group, Rgba, Surface, inked};
use crate::stage::{Round, Stage};
use crate::view::View;

/// What a node's paint comes to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seen {
    /// `None` where it says nothing: then its kind has a ground of its own, or none.
    pub fills: Option<Vec<Filled>>,
    pub ink: Option<Rgba>,
    pub edge: Option<([f32; 4], Rgba)>,
    pub corners: Option<[f32; 4]>,
    pub shade: Option<f32>,
    pub opacity: f32,
    pub turn: f32,
    pub scale: f32,
    pub shift: [f32; 2],
    pub at: Option<[f32; 2]>,
    pub by: Option<[f32; 2]>,
    pub cuts: bool,
    /// What of it is seen, in shares: from the left, the top, to the right, the foot.
    pub part: Option<[f32; 4]>,
    pub is_hidden: bool,
    pub cursor: Option<Cursor>,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            fills: None,
            ink: None,
            edge: None,
            corners: None,
            shade: None,
            opacity: 1.0,
            turn: 0.0,
            scale: 1.0,
            shift: [0.0; 2],
            at: None,
            by: None,
            cuts: false,
            part: None,
            is_hidden: false,
            cursor: None,
        }
    }
}

const fn sides(own: Sides) -> [f32; 4] {
    [own.top, own.right, own.bottom, own.left]
}

/// The radii of corners, before they are fitted to a rectangle.
pub(crate) fn radii(own: Corners) -> [f32; 4] {
    let all = |round: Round| [round.radius(); 4];
    match own {
        Corners::Tile => all(Round::Tile),
        Corners::Control => all(Round::Control),
        Corners::Card => all(Round::Medium),
        Corners::Round => all(Round::Full),
        Corners::Points(own) => own,
    }
}

/// `paint` for a node where it stands; `color` finds a colour in the theme and `ink` is that of what
/// stands around it.
pub(crate) fn seen(
    paint: &Paint,
    own: &dyn Around,
    ink: Rgba,
    color: impl Fn(Color) -> Rgba,
) -> Seen {
    let found = |own: Color, ink: Rgba| inked(own, ink).unwrap_or_else(&color);
    // Its own ink may be a fainter one of what is around it; what else it says is about its own.
    let own_ink = paint.ink.map(|own| found(own, ink));
    let ink = own_ink.unwrap_or(ink);
    let stops = |own: &[Stop]| own.iter().map(|own| (own.at, found(own.color, ink))).collect();
    let fill = |fill: &Fill| match fill {
        Fill::Color(own) => Filled::Color(found(*own, ink)),
        Fill::Along { angle, stops: own } => Filled::Along { angle: *angle, stops: stops(own) },
        Fill::Around { at, reach, stops: own } => {
            Filled::Around { at: *at, reach: *reach, stops: stops(own) }
        }
        Fill::Turning { at, stops: own } => Filled::Turning { at: *at, stops: stops(own) },
        Fill::Follows { at, stops: all } => Filled::Color(at_value(at.now(own), &stops(all))),
        Fill::Picture { picture, fit, focus } => Filled::Picture {
            picture: picture.clone(),
            fit: *fit,
            focus: focus.unwrap_or([0.5; 2]),
            opacity: 1.0,
        },
    };
    let amount = |amount: &Option<_>, rest: f32| -> f32 {
        amount.as_ref().map_or(rest, |amount: &backspin_contract::view::Amount| {
            let now = amount.now(own);
            if now.is_finite() { now } else { rest }
        })
    };
    let two = |own_two: &Option<[backspin_contract::view::Amount; 2]>| {
        own_two.as_ref().map(|two| two.each_ref().map(|one| one.now(own)))
    };
    Seen {
        fills: paint.fill.as_ref().map(|own| own.iter().map(fill).collect()),
        ink: own_ink,
        edge: paint.edge.map(|Edge { width, color }| (sides(width), found(color, ink))),
        corners: paint.corners.map(radii),
        shade: paint.shade.map(|own| match own {
            Shade::Flat => 0.0,
            Shade::Raised => 1.0,
            Shade::Floating => 2.0,
        }),
        opacity: amount(&paint.opacity, 1.0).clamp(0.0, 1.0),
        turn: amount(&paint.turn, 0.0),
        scale: amount(&paint.scale, 1.0),
        shift: two(&paint.shift).unwrap_or_default(),
        at: two(&paint.at),
        by: paint.by,
        cuts: paint.cuts.unwrap_or_default(),
        part: paint.part.as_ref().map(|all| all.each_ref().map(|one| one.now(own))),
        is_hidden: paint.is_hidden.unwrap_or_default(),
        cursor: paint.cursor,
    }
}

/// The colour at `at` among colours at rising numbers, mixed between two of them.
fn at_value(at: f32, stops: &[(f32, Rgba)]) -> Rgba {
    let next = stops.partition_point(|(own, _)| *own <= at);
    match (next.checked_sub(1).and_then(|at| stops.get(at)), stops.get(next)) {
        (Some((from, low)), Some((to, high))) => low.toward(*high, (at - from) / (to - from)),
        (Some((_, own)), None) | (None, Some((_, own))) => *own,
        (None, None) => Rgba::CLEAR,
    }
}

/// The part of `rect` between these shares of it.
fn part(rect: Rect, [left, top, right, foot]: [f32; 4]) -> Rect {
    let at = |x: f32, y: f32| {
        let [x, y] = [x, y].map(|own| if own.is_finite() { own.clamp(0.0, 1.0) } else { 0.0 });
        Pos::new(rect.width().mul_add(x, rect.min.x), rect.height().mul_add(y, rect.min.y))
    };
    let from = at(left, top);
    let to = at(right, foot);
    Rect::new(from, Pos::new(to.x.max(from.x), to.y.max(from.y)))
}

fn number(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

fn four(from: [f32; 4], to: [f32; 4], part: f32) -> [f32; 4] {
    std::array::from_fn(|at| {
        let own = |four: [f32; 4]| four.get(at).copied().unwrap_or_default();
        number(own(from), own(to), part)
    })
}

/// Between two that may not be said; one that is not is as `rest`.
fn some<T: Copy>(
    (from, to): (Option<T>, Option<T>),
    rest: T,
    between: impl Fn(T, T) -> T,
) -> Option<T> {
    (from.is_some() || to.is_some()).then(|| between(from.unwrap_or(rest), to.unwrap_or(rest)))
}

impl Seen {
    /// Between it and `to`, at a share of the way; a little beyond where the way goes there.
    pub fn toward(&self, to: &Self, part: f32) -> Self {
        let within = part.clamp(0.0, 1.0);
        let ink = match (self.ink, to.ink) {
            (Some(from), Some(to)) => Some(from.toward(to, within)),
            (from, to) => to.or(from.filter(|_| within < 1.0)),
        };
        let edge = some((self.edge, to.edge), ([0.0; 4], Rgba::CLEAR), |from, to| {
            (four(from.0, to.0, within), from.1.toward(to.1, within))
        });
        Self {
            fills: fills(self.fills.as_deref(), to.fills.as_deref(), within),
            ink,
            edge,
            corners: some(
                (self.corners, to.corners),
                to.corners.unwrap_or_default(),
                |from, to| four(from, to, within),
            ),
            shade: some((self.shade, to.shade), 0.0, |from, to| number(from, to, within)),
            opacity: number(self.opacity, to.opacity, within),
            turn: number(self.turn, to.turn, part),
            scale: number(self.scale, to.scale, part).max(0.0),
            shift: [0, 1].map(|at| number(self.shift[at], to.shift[at], part)),
            at: match (self.at, to.at) {
                (Some(from), Some(to)) => {
                    Some([number(from[0], to[0], part), number(from[1], to[1], part)])
                }
                (_, to) => to,
            },
            by: to.by,
            // What comes is there at once, and what goes stays until it is gone.
            is_hidden: self.is_hidden && to.is_hidden,
            cuts: to.cuts,
            part: some((self.part, to.part), [0.0, 0.0, 1.0, 1.0], |from, to| four(from, to, part)),
            cursor: to.cursor,
        }
        .fading((self.is_hidden, to.is_hidden), within)
    }

    /// One that is hidden or shown on this way fades.
    fn fading(mut self, (from, to): (bool, bool), part: f32) -> Self {
        match (from, to) {
            (true, false) => self.opacity *= part,
            (false, true) => self.opacity *= 1.0 - part,
            _ => {}
        }
        self
    }

    /// What it does to all of the node in `rect` as one.
    pub fn group(&self, rect: Rect) -> Group {
        Group {
            around: rect.center(),
            turn: self.turn,
            scale: self.scale,
            shift: self.shift,
            opacity: self.opacity,
            cut: self.part.map(|own| part(rect, own)).or_else(|| self.cuts.then_some(rect)),
        }
    }

    /// Whether it has a surface of its own to draw.
    pub const fn has_surface(&self) -> bool {
        self.fills.is_some() || self.edge.is_some() || self.shade.is_some()
    }

    /// Its corners, where its kind has `own`. An edge on some of the sides is a line, and a line has
    /// no round corners.
    pub fn corners(&self, own: [f32; 4]) -> [f32; 4] {
        let is_line = self.edge.is_some_and(|(width, _)| {
            width.iter().any(|own| *own > 0.0) && width.iter().any(|own| *own <= 0.0)
        });
        self.corners.unwrap_or(if is_line { [0.0; 4] } else { own })
    }

    /// Its surface in `rect`, laid over what its kind has by itself.
    pub fn surface(self, rect: Rect, own: &Ground) -> Surface {
        let corners = self.corners(own.corners);
        let line = self
            .edge
            .or(own.edge)
            .filter(|(width, color)| !color.is_clear() && width.iter().any(|width| *width > 0.0));
        Surface {
            form: Form::Rect { rect, corners: crate::paint::outline::fitting(corners, rect) },
            around: rect,
            fills: self.fills.unwrap_or_else(|| own.fill.map(Filled::Color).into_iter().collect()),
            line: line.map(|(width, color)| Along::Sides { width, color }),
            shade: self.shade.unwrap_or(own.shade),
        }
    }
}

/// What a kind has under it by itself.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Ground {
    pub fill: Option<Rgba>,
    pub edge: Option<([f32; 4], Rgba)>,
    pub corners: [f32; 4],
    /// See [`Surface::shade`].
    pub shade: f32,
}

fn faded(own: &Filled, by: f32) -> Filled {
    let all = |stops: &[(f32, Rgba)]| stops.iter().map(|(at, own)| (*at, own.faded(by))).collect();
    match own {
        Filled::Color(own) => Filled::Color(own.faded(by)),
        Filled::Along { angle, stops } => Filled::Along { angle: *angle, stops: all(stops) },
        Filled::Around { at, reach, stops } => {
            Filled::Around { at: *at, reach: *reach, stops: all(stops) }
        }
        Filled::Turning { at, stops } => Filled::Turning { at: *at, stops: all(stops) },
        Filled::Picture { picture, fit, focus, opacity } => Filled::Picture {
            picture: picture.clone(),
            fit: *fit,
            focus: *focus,
            opacity: opacity * by,
        },
    }
}

/// Between two grounds of the same kind; `None` when they are not.
fn between(from: &Filled, to: &Filled, part: f32) -> Option<Filled> {
    let run = |from: &[(f32, Rgba)], to: &[(f32, Rgba)]| -> Option<Vec<(f32, Rgba)>> {
        let pairs = || from.iter().zip(to);
        let both =
            pairs().map(|((a, from), (b, to))| (number(*a, *b, part), from.toward(*to, part)));
        (from.len() == to.len()).then(|| both.collect())
    };
    let two = |from: &[f32; 2], to: &[f32; 2]| {
        [number(from[0], to[0], part), number(from[1], to[1], part)]
    };
    Some(match (from, to) {
        (Filled::Color(from), Filled::Color(to)) => Filled::Color(from.toward(*to, part)),
        (Filled::Along { angle: from, stops: a }, Filled::Along { angle: to, stops: b }) => {
            Filled::Along { angle: number(*from, *to, part), stops: run(a, b)? }
        }
        (
            Filled::Around { at: from, reach: near, stops: a },
            Filled::Around { at: to, reach: far, stops: b },
        ) => Filled::Around {
            at: two(from, to),
            reach: number(*near, *far, part),
            stops: run(a, b)?,
        },
        (Filled::Turning { at: from, stops: a }, Filled::Turning { at: to, stops: b }) => {
            Filled::Turning { at: two(from, to), stops: run(a, b)? }
        }
        (from, to) if from == to => to.clone(),
        _ => return None,
    })
}

/// Grounds on the way from one to the other: each runs into its like, or the old ones go while the
/// new ones come over them.
fn fills(from: Option<&[Filled]>, to: Option<&[Filled]>, part: f32) -> Option<Vec<Filled>> {
    if from.is_none() && to.is_none() {
        return None;
    }
    let (from, to) = (from.unwrap_or_default(), to.unwrap_or_default());
    let pairs = || from.iter().zip(to).map(|(from, to)| between(from, to, part));
    if from.len() == to.len()
        && let Some(all) = pairs().collect::<Option<Vec<_>>>()
    {
        return Some(all);
    }
    let old = from.iter().map(|own| faded(own, 1.0 - part));
    Some(old.chain(to.iter().map(|own| faded(own, part))).collect())
}

#[expect(clippy::multiple_inherent_impl, reason = "how a node looks stands in a file of its own")]
impl<'d, S: Stage<'d>> View<'d, S> {
    /// The colour the contract names, for something in the node being drawn.
    pub(crate) fn rgba(&self, own: Color) -> Rgba {
        inked(own, self.ink()).unwrap_or_else(|own| self.stage.color(own))
    }

    /// The ink of the node being drawn.
    pub(crate) fn ink(&self) -> Rgba {
        self.given.ink.unwrap_or_else(|| self.stage.color(Color::Text))
    }

    /// The paint of the entry `at` in this frame, and what it is without what the hand does.
    pub(crate) fn paint_of(&mut self, at: usize) -> (Seen, Option<Seen>) {
        let (ink, width) = (self.ink(), self.given.width);
        let (stage, alive) = (&self.stage, &mut self.alive);
        alive.paint((at, width), |paint, eyes| seen(paint, eyes, ink, |own| stage.color(own)))
    }

    /// Where a rectangle that lies in the groups around the node being drawn is seen, as the box
    /// around it.
    pub(crate) fn seen_at(&self, rect: Rect) -> Rect {
        if self.groups.is_empty() {
            return rect;
        }
        let Rect { min, max } = rect;
        let corners = [min, Pos::new(max.x, min.y), max, Pos::new(min.x, max.y)];
        let at = corners.map(|at| self.groups.iter().rev().fold(at, |at, own| own.at(at)));
        let [x, y] = [at.map(|own| own.x), at.map(|own| own.y)];
        let least = |all: [f32; 4]| all.into_iter().fold(f32::INFINITY, f32::min);
        let most = |all: [f32; 4]| all.into_iter().fold(f32::NEG_INFINITY, f32::max);
        Rect::new(Pos::new(least(x), least(y)), Pos::new(most(x), most(y)))
    }

    /// The other way around: the point of the node being drawn that is seen at `at`.
    pub(crate) fn under(&self, at: Pos) -> Pos {
        self.groups.iter().fold(at, |at, own| own.back(at))
    }

    /// Whether the entry `at` is in this state now.
    pub(crate) fn is(&self, at: usize, state: State) -> bool {
        self.alive.ask(at, self.given.width, |own| own.is(state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba = Rgba([200, 0, 0, 255]);
    const BLUE: Rgba = Rgba([0, 0, 200, 255]);

    fn filled(own: impl IntoIterator<Item = Filled>) -> Seen {
        Seen { fills: Some(own.into_iter().collect()), ..Seen::default() }
    }

    #[test]
    fn a_ground_runs_into_its_like_and_else_one_goes_while_the_other_comes() {
        let run = |from, to| Filled::Along { angle: 0.0, stops: vec![(0.0, from), (1.0, to)] };
        let cases = [
            (
                vec![Filled::Color(RED)],
                vec![Filled::Color(BLUE)],
                vec![Filled::Color(Rgba([100, 0, 100, 255]))],
            ),
            (vec![], vec![Filled::Color(BLUE)], vec![Filled::Color(Rgba([0, 0, 200, 128]))]),
            (
                vec![Filled::Color(RED)],
                vec![run(RED, BLUE)],
                vec![Filled::Color(RED.faded(0.5)), run(RED.faded(0.5), BLUE.faded(0.5))],
            ),
            (vec![run(RED, RED)], vec![run(RED, BLUE)], vec![run(RED, Rgba([100, 0, 100, 255]))]),
        ];
        for (from, to, expected) in cases {
            let half = filled(from).toward(&filled(to), 0.5);
            assert_eq!(half.fills, Some(expected));
        }
    }

    #[test]
    fn what_is_shown_or_hidden_on_the_way_fades() {
        let hidden = Seen { is_hidden: true, ..Seen::default() };
        let there = Seen::default();
        let half = |from: &Seen, to: &Seen| {
            let own = from.toward(to, 0.25);
            (own.is_hidden, own.opacity)
        };
        assert_eq!(half(&hidden, &there), (false, 0.25));
        assert_eq!(half(&there, &hidden), (false, 0.75));
        assert_eq!(half(&hidden, &hidden), (true, 1.0));
    }

    #[test]
    fn a_spring_goes_beyond_with_places_and_never_with_colours() {
        let from = Seen { edge: Some(([1.0; 4], RED)), ..Seen::default() };
        let to = Seen { scale: 2.0, turn: 90.0, edge: Some(([2.0; 4], BLUE)), ..Seen::default() };
        let own = from.toward(&to, 1.1);
        assert!((own.scale - 2.1).abs() < 1e-4 && (own.turn - 99.0).abs() < 1e-3);
        assert_eq!(own.edge, Some(([2.0; 4], BLUE)));
    }
}
