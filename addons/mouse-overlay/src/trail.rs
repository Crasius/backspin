//! The way of the mouse over the last moments before a time, on a pad that is 1 wide and 1 high.
//!
//! It is a function of the recorded input and that time alone: a jump, a pause and an export show
//! the same line for the same picture. The way is the sum of the mouse's steps; the three modes
//! differ in where a point of it lands:
//!
//! - **Wrap**: what leaves at one edge goes on at the opposite one.
//! - **Pan**: the mouse stays in the middle and its way moves under it, cut at the edge.
//! - **Spring**: the way is pulled back to the middle, so a flick shows as a swing. Far swings are
//!   bent, so the line stays on the pad.

use backspin::input::{Buttons, Input, Moved};
use backspin::prelude::*;

use crate::look::{Look, Mode};

/// The distance between two dots of the pad.
pub const DOTS: f32 = 0.125;
/// How long the ring of a click grows, in milliseconds.
const RING: i64 = 300;
/// Between two points of the spring's way home while the mouse rests, in milliseconds.
const HOME_STEP: i64 = 16;
/// A mouse that says nothing for longer has rested, in milliseconds.
const GAP: i64 = 8;
/// How much of a step's speed the smoothed speed takes.
const BLEND: f32 = 0.35;
/// The speed, in pads a second, that counts as full.
const FULL: f64 = 4.0;
/// The swing up to which the spring is drawn as it is, and the room in which larger ones are bent.
const KNEE: f64 = 0.35;
const ROOM: f64 = 0.13;
/// The edges one step is followed over before it jumps to its end.
const CROSSINGS: usize = 16;

/// A point of the line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: [f32; 2],
    /// 0 is now, 1 is about to go.
    pub age: f32,
    /// 0 to 1.
    pub speed: f32,
    pub is_held: bool,
    /// The line does not come here from the point before.
    pub is_new: bool,
}

/// What a click leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub at: [f32; 2],
    pub age: f32,
    pub is_right: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    /// From the oldest to the mouse.
    pub points: Vec<Point>,
    /// Where the mouse is.
    pub head: [f32; 2],
    pub is_held: bool,
    pub rings: Vec<Ring>,
    /// Where the first dot of the pad stands.
    pub dots: [f32; 2],
}

/// How far back the line of a look looks.
pub fn past(look: &Look) -> Span {
    // After six times the spring's own a swing is gone; the speed forgets within a tenth.
    #[expect(clippy::cast_possible_truncation, reason = "a few seconds")]
    let before = if look.mode == Mode::Spring { (look.spring * 6.0) as i64 } else { 100 };
    millis(look.trail + before)
}

/// A point of the way before it lies on the pad.
#[derive(Clone, Copy)]
struct Raw {
    at: [f64; 2],
    age: f32,
    speed: f32,
    is_held: bool,
}

/// Puts the way onto the pad.
struct Placer {
    points: Vec<Point>,
    padding: f64,
    is_wrapping: bool,
    last: Option<Raw>,
    /// Wrap: the pad the line is on, counted from the first.
    cell: [f64; 2],
    /// Pan and spring: the last point drawn is the last of the way.
    is_joined: bool,
}

/// `at` on the pad inside its padding.
fn inside(at: [f64; 2], padding: f64) -> [f32; 2] {
    #[expect(clippy::cast_possible_truncation, reason = "a place on the pad")]
    let place = |own: f64| (padding + own.clamp(0.0, 1.0) * (1.0 - 2.0 * padding)) as f32;
    at.map(place)
}

fn local(at: [f64; 2], cell: [f64; 2]) -> [f64; 2] {
    [at[0] - cell[0], at[1] - cell[1]]
}

fn is_on(at: [f64; 2]) -> bool {
    at.iter().all(|own| (0.0..=1.0).contains(own))
}

fn along(from: [f64; 2], to: [f64; 2], share: f64) -> [f64; 2] {
    [from[0] + (to[0] - from[0]) * share, from[1] + (to[1] - from[1]) * share]
}

impl Placer {
    fn put(&mut self, at: [f64; 2], raw: &Raw, is_new: bool) {
        let Raw { age, speed, is_held, .. } = *raw;
        self.points.push(Point { at: inside(at, self.padding), age, speed, is_held, is_new });
    }

    fn push(&mut self, raw: Raw) {
        match self.last.replace(raw) {
            Some(last) if self.is_wrapping => self.wrap(last.at, &raw),
            Some(last) => self.cut(last.at, &raw),
            None => {
                self.cell = if self.is_wrapping { raw.at.map(f64::floor) } else { [0.0; 2] };
                self.is_joined = is_on(local(raw.at, self.cell));
                if self.is_joined {
                    self.put(local(raw.at, self.cell), &raw, true);
                }
            }
        }
    }

    fn wrap(&mut self, mut from: [f64; 2], raw: &Raw) {
        for _ in 0..CROSSINGS {
            let Some((share, axis, side)) = exit(from, raw.at, self.cell) else {
                return self.put(local(raw.at, self.cell), raw, false);
            };
            let mut edge = along(from, raw.at, share);
            edge[axis] = self.cell[axis] + if side > 0.0 { 1.0 } else { 0.0 };
            self.put(local(edge, self.cell), raw, false);
            self.cell[axis] += side;
            self.put(local(edge, self.cell), raw, true);
            from = edge;
        }
        self.cell = raw.at.map(f64::floor);
        self.put(local(raw.at, self.cell), raw, true);
    }

    fn cut(&mut self, from: [f64; 2], raw: &Raw) {
        let Some((enter, leave)) = part_on(from, raw.at) else {
            self.is_joined = false;
            return;
        };
        if enter > 0.0 || !self.is_joined {
            self.put(along(from, raw.at, enter), raw, true);
        }
        self.put(along(from, raw.at, leave), raw, false);
        self.is_joined = leave >= 1.0;
    }
}

/// Where the way from `from` to `to` first leaves the pad `cell`: its share, the axis and the side.
fn exit(from: [f64; 2], to: [f64; 2], cell: [f64; 2]) -> Option<(f64, usize, f64)> {
    let crossing = |axis: usize| {
        let (from, to, cell) = (from[axis], to[axis], cell[axis]);
        if to >= cell + 1.0 {
            Some((((cell + 1.0 - from) / (to - from)).clamp(0.0, 1.0), axis, 1.0))
        } else if to < cell {
            Some((((cell - from) / (to - from)).clamp(0.0, 1.0), axis, -1.0))
        } else {
            None
        }
    };
    match (crossing(0), crossing(1)) {
        (Some(x), Some(y)) => Some(if y.0 < x.0 { y } else { x }),
        (x, y) => x.or(y),
    }
}

/// The shares of the way at which it comes onto the pad and leaves it.
fn part_on(from: [f64; 2], to: [f64; 2]) -> Option<(f64, f64)> {
    let (mut enter, mut leave) = (0.0_f64, 1.0_f64);
    for (from, to) in from.into_iter().zip(to) {
        let way = to - from;
        for (towards, room) in [(-way, from), (way, 1.0 - from)] {
            if towards < 0.0 {
                enter = enter.max(room / towards);
            } else if towards > 0.0 {
                leave = leave.min(room / towards);
            } else if room < 0.0 {
                return None;
            }
        }
    }
    (enter <= leave).then_some((enter, leave))
}

fn bent(swing: f64) -> f64 {
    let size = swing.abs();
    if size <= KNEE {
        return swing;
    }
    (KNEE + ROOM * (1.0 - (-(size - KNEE) / ROOM).exp())).copysign(swing)
}

/// Where the way is while the mouse's steps are followed.
struct Walk {
    mode: Mode,
    /// Steps across the pad.
    counts: f64,
    spring: f64,
    sum: [i64; 2],
    /// Pan: the sum at the time that is drawn.
    origin: [i64; 2],
    swing: [f64; 2],
    swung: i64,
}

impl Walk {
    fn fades(&self, at: i64) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a few seconds")]
        let since = (at - self.swung).max(0) as f64;
        (-since / self.spring).exp()
    }

    fn at(&self, at: i64) -> [f64; 2] {
        if self.mode == Mode::Spring {
            let fades = self.fades(at);
            return self.swing.map(|own| 0.5 + bent(own * fades));
        }
        #[expect(clippy::cast_precision_loss, reason = "far below 2^52")]
        let pads = |axis: usize| 0.5 + (self.sum[axis] - self.origin[axis]) as f64 / self.counts;
        [pads(0), pads(1)]
    }

    fn step(&mut self, own: &Moved) {
        let at = i64::from(own.at);
        self.sum = after(self.sum, own);
        let fades = self.fades(at);
        self.swing = [
            self.swing[0] * fades + f64::from(own.x) / self.counts,
            self.swing[1] * fades + f64::from(own.y) / self.counts,
        ];
        self.swung = at;
    }

    /// A step's speed, 0 to 1.
    fn speed(&self, own: &Moved, gap: i64) -> f32 {
        let pads = f64::from(own.x).hypot(f64::from(own.y)) / self.counts;
        #[expect(clippy::cast_precision_loss, reason = "at most 8")]
        let ms = gap.clamp(1, GAP) as f64;
        #[expect(clippy::cast_possible_truncation, reason = "0 to 1")]
        let share = (pads / ms * 1000.0 / FULL).min(1.0) as f32;
        share
    }
}

fn after(sum: [i64; 2], own: &Moved) -> [i64; 2] {
    [sum[0] + i64::from(own.x), sum[1] + i64::from(own.y)]
}

/// The line at `at`. `counts` is how many of the mouse's steps cross the pad.
pub fn build(input: &Input, look: &Look, counts: u32, at: Span) -> Trail {
    let from = (at - past(look)).0;
    let index = |time: i64| input.mouse.partition_point(|own| i64::from(own.at) < time);
    let (first, last) = (index(from), index(at.0 + 1));
    let (before, rows) = (&input.mouse[..first], &input.mouse[first..last]);
    let sum = before.iter().fold(input.start.mouse, after);
    let mut held = before.last().map_or(input.start.buttons, |own| own.buttons);
    let mut walk = Walk {
        mode: look.mode,
        counts: f64::from(counts.max(1)),
        spring: look.spring.max(1.0),
        sum,
        origin: [0; 2],
        swing: [0.0; 2],
        swung: from,
    };
    if look.mode == Mode::Pan {
        walk.origin = rows.iter().fold(sum, after);
    }
    let shown = (at.0 - look.trail).max(from);
    #[expect(clippy::cast_precision_loss, reason = "a few seconds")]
    let age = |time: i64| ((at.0 - time) as f32 / look.trail as f32).clamp(0.0, 1.0);
    let is_held = |buttons: Buttons| look.clicks && buttons.has(Buttons::LEFT);
    let mut placer = Placer {
        points: Vec::with_capacity(rows.len() + 8),
        padding: look.padding,
        is_wrapping: look.mode == Mode::Wrap,
        last: None,
        cell: [0.0; 2],
        is_joined: false,
    };
    let mut rings = Vec::new();
    let (mut speed, mut before) = (0.0_f32, from);
    for own in rows {
        let time = i64::from(own.at);
        if time - before > GAP {
            speed = 0.0;
        }
        if time >= shown {
            rest(&mut placer, &walk, (before.max(shown), time), age, (speed, is_held(held)));
        }
        walk.step(own);
        speed += (walk.speed(own, time - before) - speed) * BLEND;
        if time >= shown {
            let place = walk.at(time);
            placer.push(Raw { at: place, age: age(time), speed, is_held: is_held(own.buttons) });
            if look.clicks && at.0 - time < RING {
                rings.extend(ring(look, place, (held, own.buttons), at.0 - time));
            }
        }
        (held, before) = (own.buttons, time);
    }
    if before < at.0 {
        rest(&mut placer, &walk, (before.max(shown), at.0), age, (0.0, is_held(held)));
        placer.push(Raw { at: walk.at(at.0), age: 0.0, speed: 0.0, is_held: is_held(held) });
    }
    let mouse = walk.at(at.0);
    let cell = if look.mode == Mode::Wrap { mouse.map(f64::floor) } else { [0.0; 2] };
    let mut points = placer.points;
    if points.len() < 2 {
        points.clear();
    }
    Trail {
        points,
        head: inside(local(mouse, cell), look.padding),
        is_held: is_held(held),
        rings,
        dots: walk.origin.map(|own| {
            #[expect(clippy::cast_precision_loss, reason = "far below 2^52")]
            let pads = own as f64 / walk.counts * (1.0 - 2.0 * look.padding);
            #[expect(clippy::cast_possible_truncation, reason = "within one step of the dots")]
            let first = (-pads).rem_euclid(f64::from(DOTS)) as f32;
            first
        }),
    }
}

/// The way while no step moved it: where it was, and the spring's way home.
fn rest(
    placer: &mut Placer,
    walk: &Walk,
    (from, to): (i64, i64),
    age: impl Fn(i64) -> f32,
    (speed, is_held): (f32, bool),
) {
    if from >= to {
        return;
    }
    let is_first = placer.last.is_none();
    let mut point = |at| placer.push(Raw { at: walk.at(at), age: age(at), speed, is_held });
    if is_first {
        point(from);
    }
    if walk.mode == Mode::Spring {
        let mut at = from + HOME_STEP;
        while at < to {
            point(at);
            at += HOME_STEP;
        }
    }
}

/// The rings of the buttons that went down with a step at `at`, `since` milliseconds ago.
fn ring(
    look: &Look,
    at: [f64; 2],
    (before, now): (Buttons, Buttons),
    since: i64,
) -> impl Iterator<Item = Ring> {
    let on_pad = if look.mode == Mode::Wrap { local(at, at.map(f64::floor)) } else { at };
    let at = inside(on_pad, look.padding);
    #[expect(clippy::cast_precision_loss, reason = "less than 300")]
    let age = since as f32 / RING as f32;
    let buttons = [(Buttons::LEFT, false), (Buttons::RIGHT, true)].into_iter();
    let down = buttons.filter(move |(own, _)| is_on(on_pad) && now.has(*own) && !before.has(*own));
    down.map(move |(_, is_right)| Ring { at, age, is_right })
}
