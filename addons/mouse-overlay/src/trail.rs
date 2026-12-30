//! The mouse pad's model: the cursor's path over the last moments before a time, in pad units
//! (the pad is the unit square), ready to be drawn ([`crate::pad`]).
//!
//! [`build`] is a pure function of the recorded input, a look, the sensitivity and a time. It reads
//! what the mouse did in the last [`HISTORY_MS`] before that time and nothing else, so the same time
//! gives the same trail whether the player got there by playing, by a seek or in an export, from
//! the source file or from a cut of it.
//!
//! The path is the running sum of the counts over the sensitivity. The modes differ in where a
//! point of it lands on the pad:
//!
//! - **Wrap**: the position modulo the pad. A segment that crosses an edge ends there and goes
//!   on at the opposite edge (a point with `jump` starts the new piece).
//! - **Pan**: the cursor stays in the centre and the path moves under it; what leaves the pad is
//!   clipped at its edge. The dot grid's offset moves with the path.
//! - **Spring**: the position is pulled back to the centre with the look's time constant: the
//!   sum of the movement weighted by `exp(-age / tau)`. A flick shows as an excursion and comes
//!   back; while the mouse rests the line runs home. Far excursions are bent softly so the line
//!   stays on the pad.
//!
//! **Padding.** The look's inset keeps the trail off the pad's edge: the modes lay the path out
//! in pad units as above, and the last step maps every point, the head and the click rings
//! linearly into the square `inset` percent inside each edge (`Inner`). So Wrap leaves and comes
//! back in at that square's edge, Pan clips at it and Spring stays inside it, and the
//! sensitivity's counts cross that square, not the whole pad. Pan's grid offset moves
//! by the same scaled distance as the path. The plate and the grid still fill the pad.
//!
//! Each point carries its age as a share of the trail's length (the line fades by it), a
//! smoothed speed and whether the left button was held. A press within the last [`RING_MS`]
//! leaves a [`ClickRing`] at the place the cursor had then.

use backspin::input::{Buttons, Input, LEAD, Moved};

use crate::look::{Look, TrailMode};

/// How far back from the time drawn the model reads: what a clip holds before its first frame and a
/// cut keeps, so the first frame of both already has its whole past.
pub const HISTORY_MS: i64 = LEAD.0;
/// How long a click's ring grows and fades.
pub const RING_MS: i64 = 300;
/// The dot grid's spacing in pad widths.
pub const GRID_STEP: f32 = 0.125;
/// The speed, in pad widths per second, at which the line is at its thinnest or at its fast
/// colour.
pub const FULL_SPEED: f32 = 4.0;

/// The time between two points of the spring's way home while the mouse rests.
const HOME_STEP_MS: i64 = 16;
/// A mouse that reports slower than this many milliseconds apart is taken to have rested.
const REPORT_GAP_MS: i64 = 8;
/// How much of a new sample's speed the smoothed speed takes.
const SPEED_BLEND: f32 = 0.35;
/// So many samples before the first one drawn the smoothed speed is followed: of what it was before
/// them 0.65^128 is left, far less than its last digit.
const SPEED_SAMPLES: usize = 128;
/// The spring's excursion, in pad widths from the centre, up to which it is drawn as it is, and
/// the room beyond in which larger ones are bent: no excursion passes 0.48.
const SPRING_KNEE: f64 = 0.35;
const SPRING_ROOM: f64 = 0.13;
/// The edge crossings of one segment the wrap follows before it jumps to the segment's end.
pub const MAX_CROSSINGS: usize = 16;

/// One point of the trail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailPoint {
    /// The place on the pad, `0..=1` from its left and its top edge.
    pub position: [f32; 2],
    /// The point's age as a share of the trail's length: 0 is now, 1 is about to go.
    pub age: f32,
    /// The mouse's smoothed speed as a share of [`FULL_SPEED`], `0..=1`.
    pub speed: f32,
    /// The left button was held when the cursor came here.
    pub held: bool,
    /// The line does not connect from the point before: the first point, a wrap, a clipped part.
    pub jump: bool,
}

/// The ring a click leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClickRing {
    pub position: [f32; 2],
    /// The time since the press as a share of [`RING_MS`], `0..=1`.
    pub age: f32,
    /// The right button's ring (drawn hollow and dashed); else the left one's.
    pub right: bool,
}

/// The trail at one time (module doc).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trail {
    /// The path from its oldest point to the cursor.
    pub points: Vec<TrailPoint>,
    /// Where the cursor is.
    pub head: [f32; 2],
    /// Whether the left button is held now.
    pub held: bool,
    pub rings: Vec<ClickRing>,
    /// The dot grid's offset in pad widths, `0..GRID_STEP` per axis.
    pub grid: [f32; 2],
}

/// A point of the path before it is placed on the pad.
#[derive(Clone, Copy)]
struct PathPoint {
    /// The place in pad widths, unbounded; the pad's centre is 0.5.
    at: [f64; 2],
    age: f32,
    speed: f32,
    held: bool,
}

/// The square inside the look's padding that the trail is laid out in (module doc, Padding).
#[derive(Clone, Copy)]
struct Inner {
    /// The margin on each side, in pad widths.
    inset: f64,
    /// The square's side, in pad widths.
    side: f64,
}

impl Inner {
    fn of(look: &Look) -> Self {
        let inset = f64::from(look.inset.min(Look::INSET.1)) / 100.0;
        Self { inset, side: 1.0 - 2.0 * inset }
    }

    /// A place in pad units, `0..=1`, on the pad inside the padding.
    fn place(self, at: [f64; 2]) -> [f32; 2] {
        #[expect(clippy::cast_possible_truncation, reason = "a pad coordinate, clamped to 0..=1")]
        let position = at.map(|along| (self.inset + along.clamp(0.0, 1.0) * self.side) as f32);
        position
    }
}

/// Puts points on the pad: wraps them, or clips them at the pad's edge.
struct Placer<'a> {
    out: &'a mut Vec<TrailPoint>,
    inner: Inner,
    wrap: bool,
    last: Option<PathPoint>,
    /// Wrap: the pad-sized cell the piece being drawn lies in.
    cell: [f64; 2],
    /// Clip: the last point pushed is the last one of the path itself.
    connected: bool,
}

impl Placer<'_> {
    fn emit(&mut self, at: [f64; 2], from: &PathPoint, jump: bool) {
        let position = self.inner.place(at);
        self.out.push(TrailPoint {
            position,
            age: from.age,
            speed: from.speed,
            held: from.held,
            jump,
        });
    }

    fn push(&mut self, point: PathPoint) {
        let Some(last) = self.last.replace(point) else {
            self.cell = point.at.map(f64::floor);
            if self.wrap {
                self.emit(local(point.at, self.cell), &point, true);
            } else if inside(point.at) {
                self.emit(point.at, &point, true);
                self.connected = true;
            }
            return;
        };
        if self.wrap { self.wrap_to(last.at, &point) } else { self.clip_to(last.at, &point) }
    }

    /// Draws from `from` to `point`, ending the piece at each pad edge the segment crosses and
    /// starting the next one at the opposite edge.
    fn wrap_to(&mut self, mut from: [f64; 2], point: &PathPoint) {
        for _ in 0..MAX_CROSSINGS {
            let Some((share, axis, side)) = exit(from, point.at, self.cell) else {
                self.emit(local(point.at, self.cell), point, false);
                return;
            };
            let mut edge = part_way(from, point.at, share);
            if let (Some(on), Some(cell)) = (edge.get_mut(axis), self.cell.get(axis)) {
                *on = cell + if side > 0.0 { 1.0 } else { 0.0 };
            }
            self.emit(local(edge, self.cell), point, false);
            if let Some(cell) = self.cell.get_mut(axis) {
                *cell += side;
            }
            self.emit(local(edge, self.cell), point, true);
            from = edge;
        }
        self.cell = point.at.map(f64::floor);
        self.emit(local(point.at, self.cell), point, true);
    }

    /// Draws the part of the segment from `from` to `point` that lies on the pad.
    fn clip_to(&mut self, from: [f64; 2], point: &PathPoint) {
        let Some((enter, leave)) = clip(from, point.at) else {
            self.connected = false;
            return;
        };
        if enter > 0.0 || !self.connected {
            self.emit(part_way(from, point.at, enter), point, true);
        }
        self.emit(part_way(from, point.at, leave), point, false);
        self.connected = leave >= 1.0;
    }
}

/// The place `share` of the way from `from` to `to`.
fn part_way([from_x, from_y]: [f64; 2], [to_x, to_y]: [f64; 2], share: f64) -> [f64; 2] {
    [from_x + (to_x - from_x) * share, from_y + (to_y - from_y) * share]
}

/// `at` inside the pad-sized cell `cell`.
fn local(at: [f64; 2], cell: [f64; 2]) -> [f64; 2] {
    [at[0] - cell[0], at[1] - cell[1]]
}

fn inside(at: [f64; 2]) -> bool {
    at.iter().all(|along| (0.0..=1.0).contains(along))
}

/// Where the segment from `from` to `to` first leaves `cell`: the share of the segment, the axis
/// and the side (+1 or -1) of the edge it crosses. `None` when `to` lies in the cell.
fn exit(from: [f64; 2], to: [f64; 2], cell: [f64; 2]) -> Option<(f64, usize, f64)> {
    let mut first: Option<(f64, usize, f64)> = None;
    for (axis, ((from, to), cell)) in from.into_iter().zip(to).zip(cell).enumerate() {
        let crossing = if to >= cell + 1.0 {
            Some(((cell + 1.0 - from) / (to - from), 1.0))
        } else if to < cell {
            Some(((cell - from) / (to - from), -1.0))
        } else {
            None
        };
        if let Some((share, side)) = crossing
            && first.is_none_or(|(least, _, _)| share < least)
        {
            first = Some((share.clamp(0.0, 1.0), axis, side));
        }
    }
    first
}

/// The shares of the segment from `from` to `to` at which it enters and leaves the pad
/// (Liang-Barsky); `None` when no part of it lies on the pad.
fn clip(from: [f64; 2], to: [f64; 2]) -> Option<(f64, f64)> {
    let (mut enter, mut leave) = (0.0f64, 1.0f64);
    for (from, to) in from.into_iter().zip(to) {
        let delta = to - from;
        for (towards_edge, room) in [(-delta, from), (delta, 1.0 - from)] {
            if towards_edge == 0.0 {
                if room < 0.0 {
                    return None;
                }
            } else if towards_edge < 0.0 {
                enter = enter.max(room / towards_edge);
            } else {
                leave = leave.min(room / towards_edge);
            }
        }
    }
    (enter <= leave).then_some((enter, leave))
}

/// The spring's excursion as it is drawn: as it is up to the knee, bent beyond it.
fn bend(excursion: f64) -> f64 {
    let size = excursion.abs();
    if size <= SPRING_KNEE {
        return excursion;
    }
    let bent = SPRING_KNEE + SPRING_ROOM * (1.0 - (-(size - SPRING_KNEE) / SPRING_ROOM).exp());
    bent.copysign(excursion)
}

/// The walk over the samples: where the path is, in the look's mode.
struct Walk {
    mode: TrailMode,
    counts_per_pad: f64,
    fade_ms: f64,
    /// Spring: the last length of time between two samples and what of an excursion is left after
    /// it. A mouse reports at an even pace, so the next one is mostly as long.
    fades: (i64, f64),
    /// Wrap and pan: the summed counts. Pan: relative to the cursor's sum at the time drawn.
    counts: [i64; 2],
    origin: [i64; 2],
    /// Spring: the excursion in pad widths and the time it was last moved.
    spring: [f64; 2],
    spring_at: i64,
}

impl Walk {
    /// The path's place at `t_ms`, at or after the last sample walked.
    fn place(&self, t_ms: i64) -> [f64; 2] {
        match self.mode {
            TrailMode::Wrap | TrailMode::Pan => {
                #[expect(clippy::cast_precision_loss, reason = "counts far below 2^52")]
                let [x, y] = [self.counts[0] - self.origin[0], self.counts[1] - self.origin[1]]
                    .map(|counts| counts as f64 / self.counts_per_pad);
                [0.5 + x, 0.5 + y]
            }
            TrailMode::Spring => {
                let left = self.left(t_ms - self.spring_at.min(t_ms));
                self.spring.map(|excursion| 0.5 + bend(excursion * left))
            }
        }
    }

    /// What of an excursion is left `after_ms` of rest.
    fn left(&self, after_ms: i64) -> f64 {
        match after_ms {
            0 => 1.0,
            known if known == self.fades.0 => self.fades.1,
            _ => (-ms(after_ms) / self.fade_ms).exp(),
        }
    }

    fn take(&mut self, sample: &Moved) {
        self.counts = step(self.counts, sample);
        if self.mode != TrailMode::Spring {
            return;
        }
        let at = i64::from(sample.at);
        let gap_ms = at - self.spring_at.min(at);
        let left = self.left(gap_ms);
        self.fades = (gap_ms, left);
        let [x, y] = self.spring;
        self.spring = [
            x * left + f64::from(sample.x) / self.counts_per_pad,
            y * left + f64::from(sample.y) / self.counts_per_pad,
        ];
        self.spring_at = at;
    }
}

/// A length of time as the sums take it.
fn ms(of: i64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a few seconds")]
    let ms = of as f64;
    ms
}

/// The sum of the counts after `sample`.
fn step([x, y]: [i64; 2], sample: &Moved) -> [i64; 2] {
    [x + i64::from(sample.x), y + i64::from(sample.y)]
}

/// Builds the trail of `input` at `at_ms` of the clip under `look` into `out` and returns it (module
/// doc). `counts_per_pad` is the sensitivity ([`crate::look::counts_per_pad`]).
pub fn build<'a>(
    out: &'a mut Trail,
    input: &Input,
    look: &Look,
    counts_per_pad: f64,
    at_ms: i64,
) -> &'a Trail {
    out.points.clear();
    out.rings.clear();
    let history_ms = (at_ms - HISTORY_MS).max(input.from.0);
    let trail_ms = i64::from(look.trail_ms).max(1);
    let window_ms = (at_ms - trail_ms).max(input.from.0);
    // What was held from before is followed to where the model begins to read.
    let rows = &input.mouse;
    let count_before = |ms: i64| rows.partition_point(|row| i64::from(row.at) < ms);
    // The spring feels all of its past; of a sum only the speed has to be led up to the line.
    let first = match look.mode {
        TrailMode::Spring => count_before(history_ms),
        TrailMode::Wrap | TrailMode::Pan => {
            count_before(window_ms).saturating_sub(SPEED_SAMPLES).max(count_before(history_ms))
        }
    };
    let samples = &rows[first..count_before(at_ms + 1)];
    let before = &rows[..first];
    let start = before.iter().fold(input.start.mouse, step);
    let mut buttons = before.last().map_or(input.start.buttons, |row| row.buttons);
    let mut walk = Walk {
        mode: look.mode,
        counts_per_pad: counts_per_pad.max(1.0),
        fade_ms: f64::from(look.spring_ms.max(1)),
        fades: (0, 1.0),
        counts: start,
        origin: [0; 2],
        spring: [0.0; 2],
        spring_at: history_ms,
    };
    if look.mode == TrailMode::Pan {
        walk.origin = samples.iter().fold(start, step);
    }
    #[expect(clippy::cast_precision_loss, reason = "milliseconds of at most a few seconds")]
    let age = |t_ms: i64| ((at_ms - t_ms.min(at_ms)) as f32 / trail_ms as f32).min(1.0);
    let wrap = look.mode == TrailMode::Wrap;
    let inner = Inner::of(look);
    let mut placer =
        Placer { out: &mut out.points, inner, wrap, last: None, cell: [0.0; 2], connected: false };
    let (mut speed, mut last_ms) = (0.0f32, last_before(before, history_ms));
    for sample in samples {
        let t_ms = i64::from(sample.at);
        let gap_ms = t_ms - last_ms.min(t_ms);
        if gap_ms > REPORT_GAP_MS {
            speed = 0.0;
        }
        if t_ms >= window_ms {
            let held = look.clicks && buttons.has(Buttons::LEFT);
            rest(&mut placer, &walk, (last_ms.max(window_ms), t_ms), &age, (speed, held));
        }
        walk.take(sample);
        speed += (sample_speed(sample, gap_ms, walk.counts_per_pad) - speed) * SPEED_BLEND;
        if t_ms >= window_ms {
            let held = look.clicks && sample.buttons.has(Buttons::LEFT);
            let point = PathPoint { at: walk.place(t_ms), age: age(t_ms), speed, held };
            placer.push(point);
            ring(&mut out.rings, (look, inner), buttons, sample, (point.at, at_ms));
        }
        (buttons, last_ms) = (sample.buttons, t_ms);
    }
    let held = look.clicks && buttons.has(Buttons::LEFT);
    if last_ms < at_ms {
        rest(&mut placer, &walk, (last_ms.max(window_ms), at_ms), &age, (0.0, held));
        placer.push(PathPoint { at: walk.place(at_ms), age: 0.0, speed: 0.0, held });
    }
    let cursor = walk.place(at_ms);
    out.head = inner.place(if wrap { local(cursor, cursor.map(f64::floor)) } else { cursor });
    out.grid = match look.mode {
        TrailMode::Pan => {
            #[expect(clippy::cast_precision_loss, reason = "counts far below 2^52")]
            let moved = walk.origin.map(|counts| counts as f64 / walk.counts_per_pad * inner.side);
            #[expect(clippy::cast_possible_truncation, reason = "an offset within 0..GRID_STEP")]
            let grid = moved.map(|pads| (-pads).rem_euclid(f64::from(GRID_STEP)) as f32);
            grid
        }
        TrailMode::Wrap | TrailMode::Spring => [0.0; 2],
    };
    out.held = held;
    if out.points.len() < 2 {
        out.points.clear();
    }
    out
}

/// When the last sample before the walk came, for the pace of its first one; the walk's beginning when
/// that is later.
fn last_before(before: &[Moved], history_ms: i64) -> i64 {
    before.last().map_or(history_ms, |row| i64::from(row.at).max(history_ms))
}

/// The path while no sample moved it, from `span.0` to just before `span.1`: its place at the
/// span's start, and for the spring its way home in steps.
fn rest(
    placer: &mut Placer<'_>,
    walk: &Walk,
    span: (i64, i64),
    age: &impl Fn(i64) -> f32,
    (speed, held): (f32, bool),
) {
    let (from_ms, to_ms) = span;
    if from_ms >= to_ms {
        return;
    }
    let first = placer.last.is_none();
    let mut point =
        |t_ms: i64| placer.push(PathPoint { at: walk.place(t_ms), age: age(t_ms), speed, held });
    if first {
        point(from_ms);
    }
    if walk.mode == TrailMode::Spring {
        let mut home_ms = from_ms + HOME_STEP_MS;
        while home_ms < to_ms {
            point(home_ms);
            home_ms += HOME_STEP_MS;
        }
    }
}

/// A sample's speed as a share of [`FULL_SPEED`].
fn sample_speed(sample: &Moved, gap_ms: i64, counts_per_pad: f64) -> f32 {
    let counts = f64::from(sample.x).hypot(f64::from(sample.y));
    let ms = ms(gap_ms.clamp(1, REPORT_GAP_MS));
    let pads_per_sec = counts / counts_per_pad / ms * 1000.0;
    #[expect(clippy::cast_possible_truncation, reason = "a share clamped to 0..=1")]
    let share = (pads_per_sec / f64::from(FULL_SPEED)).min(1.0) as f32;
    share
}

/// Leaves a ring where a button went down with `sample`, if that was within the ring's time.
fn ring(
    rings: &mut Vec<ClickRing>,
    (look, inner): (&Look, Inner),
    before: Buttons,
    sample: &Moved,
    (at, at_ms): ([f64; 2], i64),
) {
    let since_ms = at_ms - i64::from(sample.at).min(at_ms);
    if !look.clicks || since_ms >= RING_MS {
        return;
    }
    let on_pad = if look.mode == TrailMode::Wrap { local(at, at.map(f64::floor)) } else { at };
    if !inside(on_pad) {
        return;
    }
    let position = inner.place(on_pad);
    #[expect(clippy::cast_precision_loss, reason = "less than 300 ms")]
    let age = since_ms as f32 / RING_MS as f32;
    for (button, right) in [(Buttons::LEFT, false), (Buttons::RIGHT, true)] {
        if sample.buttons.has(button) && !before.has(button) {
            rings.push(ClickRing { position, age, right });
        }
    }
}
