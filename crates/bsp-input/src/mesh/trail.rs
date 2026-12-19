//! The mouse pad's mesh: the backdrop, the line, the click rings and the head dot, drawn as an
//! instrument trace.
//!
//! The backdrop is the look's plate, in its colour and with its corners, and for the grid the
//! dots on it. A line without a plate has a dark edge under it and under the head dot, which
//! keeps it readable on a bright scene; on a plate the edge would only dull the line, so it is
//! left out.
//!
//! The line is a ribbon along the trail's points, smoothed with a Catmull-Rom curve where two
//! points are more than [`SMOOTH_FROM_PX`] apart. Its width follows the look: the base width,
//! thinner toward the tail by the taper, thinner where the mouse is fast when speed shows as
//! width, one step wider while the left button is held. Its opacity is the point's fade. Sizes
//! are in pixels of a 1080p picture and scale with the picture ([`PadSize::scale`]).

use super::Mesh;
use crate::look::{
    Backdrop, EDGE_ALPHA, GRID_ALPHA, GRID_STEP, Look, Rgb, SpeedShows, ease, fade, mix, mix_rgba,
};
use crate::trail::{Trail, TrailPoint};

/// Two points further apart than this get a curve between them.
const SMOOTH_FROM_PX: f32 = 2.0;
/// The pieces a curve between two points has at most.
const MAX_PIECES: u16 = 8;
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

    /// The line's half width and colour at `point`.
    fn at(&self, point: &TrailPoint, pass: Pass) -> (f32, [u8; 4]) {
        let look = self.look;
        let taper = 1.0 - f32::from(look.taper) / 100.0 * point.age;
        let thin =
            if look.speed == SpeedShows::Width { 1.0 - FAST_THIN * point.speed } else { 1.0 };
        let wider = if point.held { self.pad.scale } else { 0.0 };
        let half = f32::midpoint(self.width() * taper * thin, wider).max(HAIR_PX);
        let alpha = fade(point.age) * self.opacity;
        match pass {
            Pass::Edge => {
                let edge = f32::from(EDGE_ALPHA) / 255.0;
                (
                    half + EDGE_PX * self.pad.scale,
                    mix(Rgb(0, 0, 0), Rgb(0, 0, 0), 0.0, alpha * edge),
                )
            }
            Pass::Line if point.held => (half, mix(look.highlight, look.highlight, 0.0, alpha)),
            Pass::Line => {
                let fast = if look.speed == SpeedShows::Colour { point.speed } else { 0.0 };
                (half, mix(look.colour, look.fast, fast, alpha))
            }
        }
    }

    fn px(&self, pos: [f32; 2]) -> [f32; 2] {
        pos.map(|unit| unit * self.pad.px)
    }
}

/// A point on the Catmull-Rom curve from `from` to `to`, with `lead_in` before and `lead_out`
/// after.
fn curve(lead_in: [f32; 2], from: [f32; 2], to: [f32; 2], lead_out: [f32; 2], t: f32) -> [f32; 2] {
    let axis = |p0: f32, p1: f32, p2: f32, p3: f32| {
        let (t2, t3) = (t * t, t * t * t);
        0.5 * (2.0 * p1
            + (p2 - p0) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3)
    };
    [axis(lead_in[0], from[0], to[0], lead_out[0]), axis(lead_in[1], from[1], to[1], lead_out[1])]
}

/// Draws one connected piece of the trail as a ribbon.
fn strip(out: &mut Mesh, piece: &[TrailPoint], pen: &Pen<'_>, pass: Pass) {
    let pos = |index: usize| piece.get(index).map(|point| pen.px(point.pos));
    for (index, point) in piece.iter().enumerate() {
        let (half, colour) = pen.at(point, pass);
        let here = pen.px(point.pos);
        let before = index.checked_sub(1).and_then(|at| piece.get(at).map(|p| (at, p)));
        if let Some((at, from)) = before {
            let start = pen.px(from.pos);
            let apart = (here[0] - start[0]).hypot(here[1] - start[1]);
            if apart > SMOOTH_FROM_PX {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a positive count clamped to MAX_PIECES"
                )]
                let pieces = (apart / SMOOTH_FROM_PX).ceil().min(f32::from(MAX_PIECES)) as u16;
                let (from_half, from_colour) = pen.at(from, pass);
                let lead_in = at.checked_sub(1).and_then(pos).unwrap_or(start);
                let lead_out = pos(index + 1).unwrap_or(here);
                for step in 1..pieces {
                    let t = f32::from(step) / f32::from(pieces);
                    let colour = std::array::from_fn(|channel| {
                        let (a, b) = (from_colour[channel], colour[channel]);
                        crate::look::unit_to_byte(
                            (f32::from(a) + (f32::from(b) - f32::from(a)) * t) / 255.0,
                        )
                    });
                    let on_pad =
                        curve(lead_in, start, here, lead_out, t).map(|v| v.clamp(0.0, pen.pad.px));
                    out.node(on_pad, from_half + (half - from_half) * t, colour);
                }
            }
        }
        out.node(here, half, colour);
    }
    out.ribbon(false);
}

/// The plate behind the line, and the dot grid on it.
fn backdrop(out: &mut Mesh, trail: &Trail, pen: &Pen<'_>) {
    let (px, scale, look) = (pen.pad.px, pen.pad.scale, pen.look);
    if look.backdrop == Backdrop::None {
        return;
    }
    let plate = mix_rgba(look.plate, look.plate, 0.0, pen.opacity);
    if plate[3] > 0 {
        let radius = f32::from(look.plate_corners) / 10.0 * scale;
        out.plate([0.0; 2], [px; 2], radius.min(px / 2.0), plate);
    }
    if look.backdrop == Backdrop::Grid {
        let alpha = f32::from(GRID_ALPHA) / 255.0 * pen.opacity;
        let dot = mix(Rgb::WHITE, Rgb::WHITE, 0.0, alpha);
        let radius = (GRID_DOT_PX * scale).max(0.75);
        let mut y = trail.grid[1];
        while y < 1.0 {
            let mut x = trail.grid[0];
            while x < 1.0 {
                out.disc([x * px, y * px], radius, dot);
                x += GRID_STEP;
            }
            y += GRID_STEP;
        }
    }
}

/// Turns `trail` into triangles in `out` under `look`, for a pad of `pad`'s size, and returns
/// the mesh (the parent module's doc).
pub fn tessellate<'a>(out: &'a mut Mesh, trail: &Trail, look: &Look, pad: PadSize) -> &'a Mesh {
    out.clear();
    let pen = Pen { look, pad, opacity: f32::from(look.opacity) / 100.0 };
    backdrop(out, trail, &pen);
    // The dark edge is for a line without a plate (module doc).
    let edged = look.backdrop == Backdrop::None;
    let passes: &[Pass] = if edged { &[Pass::Edge, Pass::Line] } else { &[Pass::Line] };
    for &pass in passes {
        let mut rest = trail.points.as_slice();
        while !rest.is_empty() {
            // A piece runs to the point before the next jump.
            let length = 1 + rest.iter().skip(1).take_while(|point| !point.jump).count();
            let (piece, after) = rest.split_at(length);
            strip(out, piece, &pen, pass);
            rest = after;
        }
    }
    let scale = pad.scale;
    for ring in &trail.rings {
        let radius = (RING_FROM_PX + RING_GROWS_PX * ease(ring.age)) * scale;
        let rgb = if ring.right { look.colour } else { look.highlight };
        let colour = mix(rgb, rgb, 0.0, (1.0 - ring.age) * pen.opacity);
        let dashes = if ring.right { RING_DASHES } else { 0 };
        out.circle(pen.px(ring.pos), radius, RING_LINE_PX * scale / 2.0, colour, dashes);
    }
    if look.head {
        let radius = HEAD_PX * scale * (f32::from(look.width) / 20.0).max(1.0);
        let edge =
            mix(Rgb(0, 0, 0), Rgb(0, 0, 0), 0.0, f32::from(EDGE_ALPHA) / 255.0 * pen.opacity);
        let rgb = if trail.held { look.highlight } else { look.colour };
        if edged {
            out.disc(pen.px(trail.head), radius + EDGE_PX * scale, edge);
        }
        out.disc(pen.px(trail.head), radius, mix(rgb, rgb, 0.0, pen.opacity));
    }
    out
}
