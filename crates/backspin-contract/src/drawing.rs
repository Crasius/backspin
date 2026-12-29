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
    Muted,
    Faint,
    /// The theme's lines and surfaces.
    Line,
    Surface,
    /// Red, green, blue, alpha.
    Rgba(u8, u8, u8, u8),
}

impl From<Tone> for Color {
    fn from(tone: Tone) -> Self {
        Self::Tone(tone)
    }
}

/// One shape. Points are logical points from the drawing's top left.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    Line {
        points: Vec<[f32; 2]>,
        width: f32,
        color: Color,
    },
    /// A line whose strength runs from its first point to its last, for a trail that fades.
    Trail {
        points: Vec<[f32; 2]>,
        width: f32,
        color: Color,
        from: f32,
        to: f32,
    },
    Polygon {
        points: Vec<[f32; 2]>,
        fill: Color,
    },
    Rect {
        at: [f32; 2],
        size: [f32; 2],
        round: f32,
        fill: Option<Color>,
        line: Option<(f32, Color)>,
    },
    Circle {
        at: [f32; 2],
        radius: f32,
        fill: Option<Color>,
        line: Option<(f32, Color)>,
    },
    /// A smooth line whose width and colour change from point to point: ink, the trail of a mouse.
    /// The edge reaches so far beyond it on both sides and fades with it.
    Ink {
        points: Packed<Dot>,
        edge: Option<(f32, Color)>,
    },
    /// Light around a rectangle: `color` at its edge, gone `reach` points outside it.
    Glow {
        at: [f32; 2],
        size: [f32; 2],
        round: f32,
        reach: f32,
        color: Color,
    },
    /// Shapes of which only what lies in a rectangle shows: a glass filled half way.
    Cut {
        at: [f32; 2],
        size: [f32; 2],
        shapes: Vec<Shape>,
    },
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
    Text {
        at: [f32; 2],
        text: String,
        size: f32,
        color: Color,
        align: Anchor,
    },
    Icon {
        at: [f32; 2],
        size: f32,
        icon: Icon,
        color: Color,
    },
    Picture {
        at: [f32; 2],
        size: [f32; 2],
        picture: Picture,
        round: f32,
    },
}

/// The letters of a [`Shape::Word`]. A PC without the face draws the app's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Face {
    #[default]
    App,
    Bahnschrift,
    SegoeUi,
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

    fn from_bytes(bytes: [u8; 16]) -> Self {
        let mut parts = [[0; 4]; 4];
        for (own, part) in parts.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *own = *part;
        }
        let [x, y, width, color] = parts;
        Self { at: [x, y].map(f32::from_le_bytes), width: f32::from_le_bytes(width), color }
    }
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
pub struct Drawing {
    pub size: [f32; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
}

impl Drawing {
    pub fn new(width: f32, height: f32) -> Self {
        Self { size: [width, height], shapes: Vec::new() }
    }

    #[must_use]
    pub fn shape(mut self, shape: Shape) -> Self {
        self.shapes.push(shape);
        self
    }

    #[must_use]
    pub fn line(self, points: Vec<[f32; 2]>, width: f32, color: impl Into<Color>) -> Self {
        self.shape(Shape::Line { points, width, color: color.into() })
    }

    #[must_use]
    pub fn rect(self, at: [f32; 2], size: [f32; 2], round: f32, fill: impl Into<Color>) -> Self {
        self.shape(Shape::Rect { at, size, round, fill: Some(fill.into()), line: None })
    }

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
