//! The mouse pad's drawing: the backdrop, the line, the click rings and the head dot, drawn as an
//! instrument trace.
//!
//! The backdrop is the look's plate, in its colour and with its corners, and for the grid the
//! dots on it. A line without a plate has a dark edge under it and under the head dot, which
//! keeps it readable on a bright scene; on a plate the edge would only dull the line, so it is
//! left out.
//!
//! The line is a smooth one through the trail's points. Its width follows the look: the base
//! width, thinner toward the tail by the taper, thinner where the mouse is fast when speed shows as
//! width, one step wider while the left button is held. Its opacity is the point's fade. Sizes
//! are in pixels of a 1080p picture and scale with the picture ([`PadSize::scale`]).

use backspin::prelude::*;

use crate::look::{Backdrop, Look, Rgb, SpeedShows};
use crate::trail::{GRID_STEP, Trail, TrailPoint};

/// The opacity of the dark edge under the line, in 255ths: 35 %.
pub const EDGE_ALPHA: u8 = 89;
/// The opacity of the grid's dots: 22 %.
const GRID_ALPHA: u8 = 56;
/// How much thinner the line is at full speed when speed shows as width.
const FAST_THIN: f32 = 0.6;
/// The dark edge's reach beyond the line, a grid dot's radius, the head dot's radius, a ring's
/// line width and its radius at its start and its growth, in pixels at 1080p.
const EDGE_PX: f32 = 1.0;
const GRID_DOT_PX: f32 = 1.0;
const HEAD_PX: f32 = 2.5;
const RING_LINE_PX: f32 = 1.5;
const RING_FROM_PX: f32 = 4.0;
const RING_GROWS_PX: f32 = 14.0;
/// The dashes of the right button's ring.
const RING_DASHES: u8 = 8;
/// The thinnest half width the tail tapers to, in pixels.
const HAIR_PX: f32 = 0.2;

/// The pad's size on the picture it is drawn over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadSize {
    /// The pad's side in pixels.
    pub px: f32,
    /// The picture's height over 1080: what a look's pixel sizes scale by.
    pub scale: f32,
}

/// Smooth start and stop over `0..=1`.
fn ease(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// The opacity of a trail point whose age is `age` of the trail's length (`0..=1`).
fn fade(age: f32) -> f32 {
    ease(1.0 - age)
}

/// `0..=1` as a byte.
fn unit_to_byte(unit: f32) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 before the cast"
    )]
    let byte = (unit.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

/// A colour between `from` and `to`, with `alpha` of `0..=1` over it.
fn mix(from: Rgb, to: Rgb, share: f32, alpha: f32) -> [u8; 4] {
    let share = share.clamp(0.0, 1.0);
    let channel = |from: u8, to: u8| {
        let (from, to) = (f32::from(from), f32::from(to));
        unit_to_byte((from + (to - from) * share) / 255.0)
    };
    [channel(from.0, to.0), channel(from.1, to.1), channel(from.2, to.2), unit_to_byte(alpha)]
}

/// `rgb` with `alpha` of `0..=1` over it.
fn ink(rgb: Rgb, alpha: f32) -> Color {
    Color::Rgba(rgb.0, rgb.1, rgb.2, unit_to_byte(alpha))
}

/// Which of the line's two ribbons is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    /// The dark edge under the line.
    Edge,
    Line,
}

/// What the look makes of one trail point.
struct Pen<'a> {
    look: &'a Look,
    pad: PadSize,
    opacity: f32,
}

impl Pen<'_> {
    fn width(&self) -> f32 {
        f32::from(self.look.width) / 10.0 * self.pad.scale
    }

    /// The line at `point`.
    fn at(&self, point: &TrailPoint, pass: Pass) -> Dot {
        let look = self.look;
        let taper = 1.0 - f32::from(look.taper) / 100.0 * point.age;
        let thin =
            if look.speed == SpeedShows::Width { 1.0 - FAST_THIN * point.speed } else { 1.0 };
        let wider = if point.held { self.pad.scale } else { 0.0 };
        let half = f32::midpoint(self.width() * taper * thin, wider).max(HAIR_PX);
        let alpha = fade(point.age) * self.opacity;
        let (half, color) = match pass {
            Pass::Edge => {
                let edge = f32::from(EDGE_ALPHA) / 255.0;
                (half + EDGE_PX * self.pad.scale, mix(Rgb::BLACK, Rgb::BLACK, 0.0, alpha * edge))
            }
            Pass::Line if point.held => (half, mix(look.highlight, look.highlight, 0.0, alpha)),
            Pass::Line => {
                let fast = if look.speed == SpeedShows::Colour { point.speed } else { 0.0 };
                (half, mix(look.colour, look.fast, fast, alpha))
            }
        };
        Dot { at: self.px(point.position), width: half * 2.0, color }
    }

    fn px(&self, position: [f32; 2]) -> [f32; 2] {
        position.map(|unit| unit * self.pad.px)
    }
}

/// The plate behind the line, and the dot grid on it.
fn backdrop(mut out: Drawing, trail: &Trail, pen: &Pen<'_>) -> Drawing {
    let (px, scale, look) = (pen.pad.px, pen.pad.scale, pen.look);
    if look.backdrop == Backdrop::None {
        return out;
    }
    if look.plate_alpha > 0 {
        let radius = f32::from(look.plate_corners) / 10.0 * scale;
        let plate = ink(look.plate, f32::from(look.plate_alpha) / 255.0 * pen.opacity);
        out = out.rect([0.0; 2], [px; 2], radius.min(px / 2.0), plate);
    }
    if look.backdrop == Backdrop::Grid {
        let dot = ink(Rgb::WHITE, f32::from(GRID_ALPHA) / 255.0 * pen.opacity);
        let radius = (GRID_DOT_PX * scale).max(0.75);
        let mut y = trail.grid[1];
        while y < 1.0 {
            let mut x = trail.grid[0];
            while x < 1.0 {
                out = out.circle([x * px, y * px], radius, dot);
                x += GRID_STEP;
            }
            y += GRID_STEP;
        }
    }
    out
}

/// Draws `trail` under `look`, for a pad of `pad`'s size (module doc).
pub fn draw(trail: &Trail, look: &Look, pad: PadSize) -> Drawing {
    let pen = Pen { look, pad, opacity: f32::from(look.opacity) / 100.0 };
    let mut out = backdrop(Drawing::new(pad.px, pad.px), trail, &pen);
    // The dark edge is for a line without a plate (module doc).
    let edged = look.backdrop == Backdrop::None;
    let passes: &[Pass] = if edged { &[Pass::Edge, Pass::Line] } else { &[Pass::Line] };
    for &pass in passes {
        let mut rest = trail.points.as_slice();
        while !rest.is_empty() {
            // A piece runs to the point before the next jump.
            let length = 1 + rest.iter().skip(1).take_while(|point| !point.jump).count();
            let (piece, after) = rest.split_at(length);
            let points = piece.iter().map(|point| pen.at(point, pass)).collect();
            out = out.shape(Shape::Ink { points });
            rest = after;
        }
    }
    let scale = pad.scale;
    for ring in &trail.rings {
        let radius = (RING_FROM_PX + RING_GROWS_PX * ease(ring.age)) * scale;
        let rgb = if ring.right { look.colour } else { look.highlight };
        let color = ink(rgb, (1.0 - ring.age) * pen.opacity);
        out = out.shape(Shape::Circle {
            at: pen.px(ring.position),
            radius,
            fill: None,
            line: Some(Stroke { width: RING_LINE_PX * scale, color }),
            dashes: if ring.right { RING_DASHES } else { 0 },
        });
    }
    if look.head {
        let radius = HEAD_PX * scale * (f32::from(look.width) / 20.0).max(1.0);
        let rgb = if trail.held { look.highlight } else { look.colour };
        if edged {
            let edge = ink(Rgb::BLACK, f32::from(EDGE_ALPHA) / 255.0 * pen.opacity);
            out = out.circle(pen.px(trail.head), radius + EDGE_PX * scale, edge);
        }
        out = out.circle(pen.px(trail.head), radius, ink(rgb, pen.opacity));
    }
    out
}
