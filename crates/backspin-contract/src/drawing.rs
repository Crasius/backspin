//! Free drawing: a list of shapes, for a chart, a map, or a layer over the player's picture.
//!
//! Most shapes are only paint. A [`Part`] is one that can do what a node can: it has a look with
//! states, turns, is touched and has a name for a screen reader. A site of a map, a slice of a ring,
//! the needle of a gauge.

use serde::{Deserialize, Serialize};

use crate::is_default;
use crate::packed::{Packed, Row};
use crate::view::when::is_by_itself;
use crate::view::{Amount, Fill, Icon, Look, Paint, Picture, Reaction, State, Stop, Tone};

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
    /// One in a dark theme and one in a light: red, green, blue, alpha.
    Pair([u8; 4], [u8; 4]),
    /// A colour of the theme, as strong as this of 255.
    Of(Hue, u8),
}

/// What the theme has a colour for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Hue {
    Tone(Tone),
    /// The words of what it stands in ([`crate::view::Paint::ink`]).
    #[default]
    Ink,
    Text,
    Muted,
    Faint,
    Line,
    /// The line around a control.
    Edge,
    /// The page.
    Ground,
    /// A card.
    Surface,
    /// A button at rest.
    Control,
    /// Something to type in.
    Field,
    /// Laid over any of them while the pointer is there, and while it is pressed.
    Hover,
    Pressed,
    /// Words on the accent.
    OnAccent,
    /// What is under words on a picture.
    Scrim,
    /// Words on a picture.
    OnPicture,
}

impl Color {
    pub const INK: Self = Self::Of(Hue::Ink, 255);
    pub const EDGE: Self = Self::Of(Hue::Edge, 255);
    pub const GROUND: Self = Self::Of(Hue::Ground, 255);
    pub const CONTROL: Self = Self::Of(Hue::Control, 255);
    pub const FIELD: Self = Self::Of(Hue::Field, 255);
    pub const HOVER: Self = Self::Of(Hue::Hover, 255);
    pub const PRESSED: Self = Self::Of(Hue::Pressed, 255);
    pub const ON_ACCENT: Self = Self::Of(Hue::OnAccent, 255);
    pub const SCRIM: Self = Self::Of(Hue::Scrim, 255);
    pub const ON_PICTURE: Self = Self::Of(Hue::OnPicture, 255);

    /// The same, this strong: 0 is gone, 1 as it is.
    #[must_use]
    pub fn faded(self, strength: f32) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a share of a byte"
        )]
        let less = |own: u8| (f32::from(own) * strength.clamp(0.0, 1.0)).round() as u8;
        match self {
            Self::Tone(own) => Self::Of(Hue::Tone(own), less(255)),
            Self::Text => Self::Of(Hue::Text, less(255)),
            Self::Muted => Self::Of(Hue::Muted, less(255)),
            Self::Faint => Self::Of(Hue::Faint, less(255)),
            Self::Line => Self::Of(Hue::Line, less(255)),
            Self::Surface => Self::Of(Hue::Surface, less(255)),
            Self::Rgba(red, green, blue, alpha) => Self::Rgba(red, green, blue, less(alpha)),
            Self::Pair(dark, light) => {
                let [dark, light] =
                    [dark, light].map(|[red, green, blue, alpha]| [red, green, blue, less(alpha)]);
                Self::Pair(dark, light)
            }
            Self::Of(own, before) => Self::Of(own, less(before)),
        }
    }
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
    Circle {
        at: [f32; 2],
        radius: f32,
        fill: Option<Color>,
        line: Option<Stroke>,
        /// How many dashes the line has, with gaps of their own length; 0 for a whole one.
        #[serde(default, skip_serializing_if = "is_default")]
        dashes: u8,
    },
    /// A smooth line whose width and colour change from point to point: ink, the trail of a mouse.
    /// Where two points stand apart it is a curve, which stays within the drawing.
    Ink { points: Packed<Dot> },
    /// Light around a rectangle: `color` at its edge, gone `reach` points outside it.
    Glow { at: [f32; 2], size: [f32; 2], round: f32, reach: f32, color: Color },
    /// What lies under the drawing there, the picture, out of focus: frosted glass. This version
    /// draws none, so lay a plate over it.
    Blur { at: [f32; 2], size: [f32; 2], round: f32 },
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
        /// Its digits are all as wide, so a number that runs stands still.
        #[serde(default, skip_serializing_if = "is_default")]
        is_number: bool,
    },
    /// Words; `align` says which point of them stands at `at`.
    Text { at: [f32; 2], text: String, size: f32, color: Color, align: Anchor },
    /// One of the app's icons.
    Icon { at: [f32; 2], size: f32, icon: Icon, color: Color },
    /// A picture that fills the rectangle.
    Picture { at: [f32; 2], size: [f32; 2], picture: Picture, round: f32 },
    /// A shape that can do what a node can.
    Part(Box<Part>),
}

/// A shape that can do what a node can, with shapes of its own in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    /// By it the app knows the part again when the drawing changes: a hover that eases, a drag. One without
    /// a key is only seen: the pointer finds what lies under it.
    #[serde(skip_serializing_if = "is_default")]
    pub key: String,
    /// What the fill of its look fills, what its edge goes along, and where the pointer finds it.
    /// Without one the pointer does not, and it only holds its shapes together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<Outline>,
    #[serde(skip_serializing_if = "is_default")]
    pub line: LineStyle,
    /// Over its outline. They fade, turn and grow with it, and [`Hue::Ink`] in them is its ink.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
    /// The point it turns and grows around, in units of the drawing; the middle of the outline
    /// without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub around: Option<[f32; 2]>,
    /// As a node's. Nothing makes room in a drawing, so [`Look::room`] says nothing here.
    #[serde(skip_serializing_if = "is_default")]
    pub look: Look,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<Reaction>,
}

impl Part {
    /// As [`crate::view::Node::is_by_itself`].
    pub fn is_by_itself(&self, state: State) -> Option<bool> {
        is_by_itself(&self.look, None, state)
    }

    /// Every number of an action in it, as [`crate::view::Node::each_action`].
    pub fn each_action(&mut self, change: &mut impl FnMut(&mut u32)) {
        crate::view::reactions(&mut self.on, change);
        self.look.each_action(change);
        crate::view::shapes(&mut self.shapes, change);
    }
}

/// The form of a [`Part`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Outline {
    /// Its corners are those of the look.
    Rect {
        at: [f32; 2],
        size: [f32; 2],
    },
    Circle {
        at: [f32; 2],
        radius: f32,
    },
    /// A piece of a ring, or of a cake where `inner` is zero, between two angles in degrees from
    /// the top the way a clock runs.
    Ring {
        at: [f32; 2],
        inner: f32,
        outer: f32,
        from: f32,
        to: f32,
    },
    /// The corners of an area.
    Polygon(Vec<[f32; 2]>),
    /// Lines and curves. One that ends with [`Step::Close`] is an area, any other a line, which has
    /// no inside and is found within `reach` points.
    Path {
        steps: Vec<Step>,
        #[serde(default, skip_serializing_if = "is_default")]
        reach: f32,
    },
}

/// The next piece of an [`Outline::Path`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Step {
    /// Begins here.
    Start([f32; 2]),
    Line([f32; 2]),
    /// A curve that is pulled to the first point and ends at the second.
    Bend([f32; 2], [f32; 2]),
    /// A curve that leaves towards the first point, comes from the second and ends at the third.
    Curve([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

/// How the line along an [`Outline`] is drawn; its width and colour are the look's
/// ([`crate::view::Paint::edge`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineStyle {
    /// Its ends are round.
    #[serde(skip_serializing_if = "is_default")]
    pub is_round: bool,
    /// So many points of line, so many without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashes: Option<[f32; 2]>,
    /// Only what lies between these two shares of its length: how far something is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim: Option<[Amount; 2]>,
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
    /// Its points are spread over the whole room, across and down each by itself, while lines,
    /// letters, icons and round corners keep their size: a chart that is as wide as its card.
    /// Else it is fitted in as a whole.
    #[serde(skip_serializing_if = "is_default")]
    pub is_spread: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shapes: Vec<Shape>,
}

impl Drawing {
    /// An empty one of this size; the points of its shapes begin at its top left.
    pub fn new(width: f32, height: f32) -> Self {
        Self { size: [width, height], ..Self::default() }
    }

    /// Every [`Part`] in it, the ones in others and in cuts too.
    pub fn each_part<'a>(&'a self, look: &mut impl FnMut(&'a Part)) {
        fn walk<'a>(all: &'a [Shape], look: &mut impl FnMut(&'a Part)) {
            for shape in all {
                match shape {
                    Shape::Part(own) => {
                        look(own);
                        walk(&own.shapes, look);
                    }
                    Shape::Cut { shapes, .. } => walk(shapes, look),
                    _ => {}
                }
            }
        }
        walk(&self.shapes, look);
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
        self.shape(Shape::Circle { at, radius, fill: Some(fill.into()), line: None, dashes: 0 })
    }

    /// Goes dark towards its foot, to `strength` from 0 to 1, so that words stand out on a
    /// picture.
    #[must_use]
    pub fn shade(self, at: [f32; 2], size: [f32; 2], strength: f32) -> Self {
        // On the way down each stop takes the same share of the light that is left.
        const STOPS: u8 = 8;
        let clear = 1.0 - strength.clamp(0.0, 1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a byte's share"
        )]
        let stop = |number: u8| {
            let at = f32::from(number) / f32::from(STOPS);
            let dark = ((1.0 - clear.powf(at)) * 255.0).round() as u8;
            Stop { at, color: Color::Rgba(0, 0, 0, dark) }
        };
        let fill = Fill::Along { angle: 90.0, stops: (0..=STOPS).map(stop).collect() };
        let paint = Paint { fill: Some(vec![fill]), ..Paint::default() };
        let look = Look { paint: Some(Box::new(paint)), ..Look::default() };
        let outline = Some(Outline::Rect { at, size });
        self.shape(Shape::Part(Box::new(Part { outline, look, ..Part::default() })))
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
