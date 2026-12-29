//! Draws how the mouse moved over the clip: a line that fades on a small pad.
//!
//! - [`look`]: what the user chooses, and what it means.
//! - [`trail`]: the way of the mouse at a time.
//! - here: the shapes of it.

mod look;
mod trail;

use backspin::prelude::*;

use look::{Behind, Look, Prefs, Rgb, Speed, WHITE};
use trail::{DOTS, Point, Trail};

/// The pad's side and the picture's height the looks are made for.
const SIDE: f32 = 238.0;
const HEIGHT: f32 = 1080.0;
/// How much thinner the line is at full speed.
const FAST_THIN: f32 = 0.6;
/// The dark edge of a line without a plate: how far it reaches, and how strong it is.
const EDGE: f32 = 1.0;
const EDGE_ALPHA: u8 = 89;
/// A dot of the pad and the mouse's own dot: their radius; how strong the first is.
const DOT: f32 = 1.0;
const DOT_ALPHA: f32 = 0.22;
const HEAD: f32 = 2.5;
/// A ring's line, its first radius, how far it grows, and the dashes of the right button's.
const RING_LINE: f32 = 1.5;
const RING_FROM: f32 = 4.0;
const RING_GROWS: f32 = 14.0;
const DASHES: u8 = 8;
/// Points nearer than this to the last one drawn add nothing one could see.
const NEAR: f32 = 1.5;
/// The thinnest the line becomes at its tail.
const HAIR: f32 = 0.4;

#[derive(Default)]
struct MouseOverlay;

impl Addon for MouseOverlay {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.overlay("pad", t!("addon.name"), Self::paint)
            .icon(Icon::MOUSE)
            .stands(1.0, 0.86)
            .needs_input();
        app.may(Permission::Input, t!("may.input"));
    }
}

impl MouseOverlay {
    fn paint(&self, clip: &Clip, frame: Frame) -> Drawing {
        let Some(about) = input::about(clip).filter(|about| about.has_mouse) else {
            return Drawing::default();
        };
        let look = settings_on::<Prefs>(clip).look();
        let from = frame.at - trail::past(&look);
        let Some(input) = input::between(clip, from, frame.at) else { return Drawing::default() };
        let trail = trail::build(&input, &look, look.counts.unwrap_or(about.reach), frame.at);
        Pad { look, scale: frame.height / HEIGHT }.draw(&trail)
    }
}

/// Smooth from 0 to 1.
fn eased(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// 0 to 1 as a byte.
fn byte(part: f32) -> u8 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let byte = (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

fn mixed(from: Rgb, to: Rgb, part: f32) -> Rgb {
    let mix = |from: u8, to: u8| {
        byte((f32::from(from) + (f32::from(to) - f32::from(from)) * part) / 255.0)
    };
    [mix(from[0], to[0]), mix(from[1], to[1]), mix(from[2], to[2])]
}

const fn rgba([red, green, blue]: Rgb, alpha: u8) -> Color {
    Color::Rgba(red, green, blue, alpha)
}

/// A pad on a picture.
struct Pad {
    look: Look,
    /// The picture's pixels per pixel of the look.
    scale: f32,
}

impl Pad {
    fn side(&self) -> f32 {
        SIDE * self.scale
    }

    fn on(&self, at: [f32; 2]) -> [f32; 2] {
        at.map(|own| own * self.side())
    }

    /// A line needs its dark edge only where no plate is behind it.
    fn has_edge(&self) -> bool {
        self.look.behind == Behind::Nothing
    }

    fn draw(&self, trail: &Trail) -> Drawing {
        let (look, scale) = (&self.look, self.scale);
        let mut drawing = self.behind(trail);
        let mut rest = trail.points.as_slice();
        while !rest.is_empty() {
            let length = 1 + rest.iter().skip(1).take_while(|point| !point.is_new).count();
            let (line, after) = rest.split_at(length);
            drawing = drawing.shape(self.line(line));
            rest = after;
        }
        for ring in &trail.rings {
            let radius = (RING_FROM + RING_GROWS * eased(ring.age)) * scale;
            let color = if ring.is_right { look.color } else { look.held };
            let color = rgba(color, byte((1.0 - ring.age) * look.opacity));
            let (at, width) = (self.on(ring.at), RING_LINE * scale);
            if ring.is_right {
                drawing.shapes.extend(dashes(at, radius).map(|points| Shape::Line {
                    points,
                    width,
                    color,
                }));
            } else {
                let line = Some(Stroke { width, color });
                drawing.shapes.push(Shape::Circle { at, radius, fill: None, line });
            }
        }
        let (at, radius) = (self.on(trail.head), HEAD * scale * (look.width / 2.0).max(1.0));
        if self.has_edge() {
            let alpha = byte(f32::from(EDGE_ALPHA) / 255.0 * look.opacity);
            drawing = drawing.circle(at, radius + EDGE * scale, rgba([0; 3], alpha));
        }
        let color = if trail.is_held { look.held } else { look.color };
        drawing.circle(at, radius, rgba(color, byte(look.opacity)))
    }

    fn behind(&self, trail: &Trail) -> Drawing {
        let (look, side) = (&self.look, self.side());
        let mut drawing = Drawing::new(side, side);
        if look.behind == Behind::Nothing {
            return drawing;
        }
        let plate = rgba(look.plate, byte(look.strength * look.opacity));
        drawing = drawing.rect([0.0; 2], [side; 2], look.corners * self.scale, plate);
        if look.behind == Behind::Dots {
            let color = rgba(WHITE, byte(DOT_ALPHA * look.opacity));
            let places = |first: f32| (0_u8..8).map(move |own| first + f32::from(own) * DOTS);
            for y in places(trail.dots[1]) {
                for x in places(trail.dots[0]) {
                    drawing = drawing.circle(self.on([x, y]), DOT * self.scale, color);
                }
            }
        }
        drawing
    }

    /// One piece of the line without what nobody could see of it.
    fn line(&self, points: &[Point]) -> Shape {
        let mut kept: Vec<Dot> = Vec::with_capacity(points.len() / 4 + 2);
        let mut last: Option<&Point> = None;
        for (index, point) in points.iter().enumerate() {
            let dot = self.dot(point);
            let is_near = kept.last().is_some_and(|own| {
                (own.at[0] - dot.at[0]).hypot(own.at[1] - dot.at[1]) < NEAR * self.scale
            });
            let is_alike = last.is_some_and(|last| last.is_held == point.is_held);
            if is_near && is_alike && index + 1 < points.len() {
                continue;
            }
            last = Some(point);
            kept.push(dot);
        }
        let edge = Stroke { width: EDGE * self.scale, color: rgba([0; 3], EDGE_ALPHA) };
        let edge = self.has_edge().then_some(edge);
        Shape::Ink { points: kept.into(), edge }
    }

    fn dot(&self, point: &Point) -> Dot {
        let look = &self.look;
        let thin = if look.speed == Speed::Width { 1.0 - FAST_THIN * point.speed } else { 1.0 };
        // The line ends in a hair, and is a step wider while the button is held.
        let wider = if point.is_held { 1.0 } else { 0.0 };
        let width = (look.width * (1.0 - point.age) * thin + wider) * self.scale;
        let fast = if look.speed == Speed::Color { point.speed } else { 0.0 };
        let color = if point.is_held { look.held } else { mixed(look.color, look.fast, fast) };
        let [red, green, blue] = color;
        let alpha = byte(eased(1.0 - point.age) * look.opacity);
        Dot { at: self.on(point.at), width: width.max(HAIR), color: [red, green, blue, alpha] }
    }
}

/// The dashes of a circle, with gaps of their own length.
fn dashes(at: [f32; 2], radius: f32) -> impl Iterator<Item = Vec<[f32; 2]>> {
    (0..DASHES).map(move |dash| {
        let point = |part: u8| {
            let turn = (f32::from(dash) + f32::from(part) / 8.0) / f32::from(DASHES);
            let (up, across) = (turn * std::f32::consts::TAU).sin_cos();
            [at[0] + across * radius, at[1] + up * radius]
        };
        (0..=4).map(point).collect()
    })
}

backspin::export!(MouseOverlay);

#[cfg(test)]
mod tests;
