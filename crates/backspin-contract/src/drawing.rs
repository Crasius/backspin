//! Free drawing: a list of shapes, for a chart, a map, or a layer over the player's picture.

use serde::{Deserialize, Serialize};

use crate::is_default;
use crate::packed::{Packed, Row};
use crate::view::{Icon, Picture, Tone};

/// A colour of the theme, or one of the add-on's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Color {
    /// A tone of the theme, which follows light, dark and the user's theme.
    Tone(Tone),
    /// The theme's words, from strong to faint.
    #[default]
    Text,
    /// Words that explain.
    Muted,
    /// Words that hardly matter.
    Faint,
    /// The theme's lines.
    Line,
    /// The theme's cards.
    Surface,
    /// Red, green, blue, alpha.
    Rgba(u8, u8, u8, u8),
}

impl From<Tone> for Color {
    fn from(tone: Tone) -> Self {
        Self::Tone(tone)
    }
}

/// The line around a shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stroke {
    pub width: f32,
    pub color: Color,
}

/// One shape. Points are logical points from the drawing's top left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    /// A line through points.
    Line { points: Vec<[f32; 2]>, width: f32, color: Color },
    /// A line whose strength runs from its first point to its last, for a trail that fades.
    Trail { points: Vec<[f32; 2]>, width: f32, color: Color, from: f32, to: f32 },
    /// A filled area whose corners are the points.
    Polygon { points: Vec<[f32; 2]>, fill: Color },
    /// A rectangle, filled, with a line around it, or both.
    Rect { at: [f32; 2], size: [f32; 2], round: f32, fill: Option<Color>, line: Option<Stroke> },
    /// The same as a circle.
    Circle { at: [f32; 2], radius: f32, fill: Option<Color>, line: Option<Stroke> },
    /// A smooth line whose width and colour change from point to point: ink, the trail of a mouse.
    /// The edge reaches its width beyond it on both sides and fades with it.
    Ink { points: Packed<Dot>, edge: Option<Stroke> },
    /// Light around a rectangle: `color` at its edge, gone `reach` points outside it.
    Glow { at: [f32; 2], size: [f32; 2], round: f32, reach: f32, color: Color },
    /// Shapes of which only what lies in a rectangle shows: a glass filled half way.
    Cut { at: [f32; 2], size: [f32; 2], shapes: Vec<Shape> },
    /// What stands on a key or a badge: the middle of its capitals is `center`, and it is drawn
    /// smaller when it is wider than `most`.
    Word {
        center: [f32; 2],
        text: String,
        size: f32,
        most: f32,
        color: Color,
        #[serde(default, skip_serializing_if = "is_default")]
        face: Face,
        #[serde(default, skip_serializing_if = "is_default")]
        is_bold: bool,
    },
    /// Words; `align` says which point of them stands at `at`.
    Text { at: [f32; 2], text: String, size: f32, color: Color, align: Anchor },
    /// One of the app's icons.
    Icon { at: [f32; 2], size: f32, icon: Icon, color: Color },
    /// A picture that fills the rectangle.
    Picture { at: [f32; 2], size: [f32; 2], picture: Picture, round: f32 },
}

/// The letters of a [`Shape::Word`], by how they look. A PC without such letters draws the app's
/// own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Face {
    #[default]
    App,
    /// Narrow and technical, as on a sign or a gauge.
    Narrow,
    /// The plain letters of Windows itself.
    Plain,
}

/// A point of a line ([`Shape::Ink`]): the line's width there and its colour as red, green, blue
/// and alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dot {
    pub at: [f32; 2],
    pub width: f32,
    pub color: [u8; 4],
}

impl Row for Dot {
    type Bytes = [u8; 16];
    const LEN: usize = 16;

    fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        let ([x, y], width) = (self.at.map(f32::to_le_bytes), self.width.to_le_bytes());
        for (own, part) in bytes.as_chunks_mut::<4>().0.iter_mut().zip([x, y, width, self.color]) {
            *own = part;
        }
        bytes
    }

    fn from_bytes(bytes: [u8; 16]) -> Option<Self> {
        let mut parts = [[0; 4]; 4];
        for (own, part) in parts.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *own = *part;
        }
        let [x, y, width, color] = parts;
        let (at, width) = ([x, y].map(f32::from_le_bytes), f32::from_le_bytes(width));
        Some(Self { at, width, color })
    }
}

/// The points of an [`Shape::Ink`] as every painter draws it: a curve through them, in steps of at
/// most `step`.
pub fn curve(points: &[Dot], step: f32) -> Vec<Dot> {
    /// The most pieces between two points.
    const MOST: u8 = 16;
    let mut drawn = Vec::with_capacity(points.len());
    for (at, &to) in points.iter().enumerate() {
        let back = |by: usize| at.checked_sub(by).and_then(|at| points.get(at)).copied();
        if let Some(from) = back(1) {
            let ends =
                [back(2).unwrap_or(from), from, to, points.get(at + 1).copied().unwrap_or(to)];
            let apart = (to.at[0] - from.at[0]).hypot(to.at[1] - from.at[1]);
            let pieces = (1..MOST).find(|own| f32::from(*own) * step >= apart).unwrap_or(MOST);
            for piece in 1..pieces {
                drawn.push(between(ends, f32::from(piece) / f32::from(pieces)));
            }
        }
        drawn.push(to);
    }
    drawn
}

/// The point `t` of the way from the second to the third, on the curve through all four.
fn between([before, from, to, after]: [Dot; 4], t: f32) -> Dot {
    let through = |a: f32, b: f32, c: f32, d: f32| {
        let bend = (2.0 * a - 5.0 * b + 4.0 * c - d) * t + (3.0 * b - a - 3.0 * c + d) * t * t;
        b + (c - a + bend) * t / 2.0
    };
    let [x, y] = [0, 1].map(|axis| {
        let own = |dot: Dot| if axis == 0 { dot.at[0] } else { dot.at[1] };
        through(own(before), own(from), own(to), own(after))
    });
    let mix = |from: f32, to: f32| from + (to - from) * t;
    let mut color = [0; 4];
    for (own, (from, to)) in color.iter_mut().zip(from.color.into_iter().zip(to.color)) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "between two bytes"
        )]
        let mixed = mix(f32::from(from), f32::from(to)).round() as u8;
        *own = mixed;
    }
    Dot { at: [x, y], width: mix(from.width, to.width), color }
}

/// Which point of a text stands at its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Anchor {
    #[default]
    LeftTop,
    CenterTop,
    RightTop,
    LeftMiddle,
    Center,
    RightMiddle,
}

/// Shapes in the order they are drawn, with the size they were made for; the app scales them
/// to the space they get.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Drawing {
    pub size: [f32; 2],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
}

impl Drawing {
    /// An empty one of this size; the points of its shapes begin at its top left.
    pub fn new(width: f32, height: f32) -> Self {
        Self { size: [width, height], shapes: Vec::new() }
    }

    /// Any [`Shape`], for what has no method here.
    #[must_use]
    pub fn shape(mut self, shape: Shape) -> Self {
        self.shapes.push(shape);
        self
    }

    /// A line through these points.
    #[must_use]
    pub fn line(self, points: Vec<[f32; 2]>, width: f32, color: impl Into<Color>) -> Self {
        self.shape(Shape::Line { points, width, color: color.into() })
    }

    /// A filled rectangle: its top left, its size, how round its corners are.
    #[must_use]
    pub fn rect(self, at: [f32; 2], size: [f32; 2], round: f32, fill: impl Into<Color>) -> Self {
        self.shape(Shape::Rect { at, size, round, fill: Some(fill.into()), line: None })
    }

    /// A filled circle around `at`.
    #[must_use]
    pub fn circle(self, at: [f32; 2], radius: f32, fill: impl Into<Color>) -> Self {
        self.shape(Shape::Circle { at, radius, fill: Some(fill.into()), line: None })
    }

    /// Goes dark towards its foot, to `strength` from 0 to 1, so that words stand out on a
    /// picture.
    #[must_use]
    pub fn shade(self, at: [f32; 2], size: [f32; 2], strength: f32) -> Self {
        // Each surface reaches to the foot and lies over the ones before: no seams between them.
        const STEPS: u8 = 48;
        let clear = (1.0 - strength.clamp(0.0, 1.0)).powf(1.0 / f32::from(STEPS));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a byte's share"
        )]
        let dark = Color::Rgba(0, 0, 0, ((1.0 - clear) * 255.0).round() as u8);
        (0..STEPS).fold(self, |drawing, step| {
            let down = size[1] * f32::from(step) / f32::from(STEPS);
            drawing.rect([at[0], at[1] + down], [size[0], size[1] - down], 0.0, dark)
        })
    }

    /// Words whose top left is `at`.
    #[must_use]
    pub fn text(
        self,
        at: [f32; 2],
        text: impl Into<String>,
        size: f32,
        color: impl Into<Color>,
    ) -> Self {
        let (text, color) = (text.into(), color.into());
        self.shape(Shape::Text { at, text, size, color, align: Anchor::LeftTop })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_goes_through_its_points_in_small_steps_and_changes_on_its_way() {
        let dot = |x, y, width, alpha| Dot { at: [x, y], width, color: [255, 0, 0, alpha] };
        let points = [dot(0.0, 0.0, 1.0, 0), dot(10.0, 0.0, 3.0, 200), dot(10.0, 10.0, 3.0, 200)];
        let drawn = curve(&points, 2.0);
        assert_eq!(drawn.len(), 11, "five pieces each");
        assert_eq!([drawn[0], drawn[5], drawn[10]], points);
        assert!(drawn[..6].is_sorted_by_key(|dot| dot.color[3]));
        assert!(drawn[7].at[0] > 10.0, "it swings out of the corner: {:?}", drawn[7]);
        assert_eq!(curve(&points[..1], 2.0), points[..1]);
    }
}
