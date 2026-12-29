//! What a surface is filled with: one colour, several that run into each other, or a picture.

use serde::{Deserialize, Serialize};

use super::{Amount, Picture, Tone};
use crate::drawing::Color;
use crate::is_default;

/// What a surface is filled with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fill {
    Color(Color),
    /// From one side to the other. At 0 degrees it runs to the right, at 90 down.
    Along {
        angle: f32,
        stops: Vec<Stop>,
    },
    /// From a point outwards; `at` in shares of the surface, `reach` in shares of its larger side.
    Around {
        at: [f32; 2],
        reach: f32,
        stops: Vec<Stop>,
    },
    /// One colour, that of these at which a value stands now; between two of them it is mixed.
    Follows {
        at: Amount,
        stops: Vec<Stop>,
    },
    /// The way a clock runs around a point, from the top: a colour wheel, a ring that fades.
    Turning {
        at: [f32; 2],
        stops: Vec<Stop>,
    },
    Picture {
        picture: Picture,
        #[serde(default, skip_serializing_if = "is_default")]
        fit: Fit,
        /// The point of the picture that stays in view when it is cut, in shares of it; the middle
        /// without one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        focus: Option<[f32; 2]>,
    },
}

impl From<Color> for Fill {
    fn from(own: Color) -> Self {
        Self::Color(own)
    }
}

impl From<Tone> for Fill {
    fn from(own: Tone) -> Self {
        Self::Color(own.into())
    }
}

impl From<Picture> for Fill {
    /// It fills the surface, and what does not fit is cut.
    fn from(picture: Picture) -> Self {
        Self::Picture { picture, fit: Fit::Cover, focus: None }
    }
}

impl Fill {
    /// From one side to the other: 0 degrees to the right, 90 down. The colours stand as far apart
    /// as each other, `Fill::along(90.0, [Color::Surface, Color::HOVER])`, or each at a share of the
    /// way: `Fill::along(90.0, [(0.0, Color::SCRIM.faded(0.0)), (0.6, Color::SCRIM)])`.
    pub fn along<C: Into<Stop>>(angle: f32, stops: impl IntoIterator<Item = C>) -> Self {
        Self::Along { angle, stops: run(stops) }
    }

    /// From a point outwards: `at` in shares of the surface, `reach` in shares of its larger side.
    pub fn around<C: Into<Stop>>(
        at: [f32; 2],
        reach: f32,
        stops: impl IntoIterator<Item = C>,
    ) -> Self {
        Self::Around { at, reach, stops: run(stops) }
    }

    /// The way a clock runs around a point, from the top.
    pub fn turning<C: Into<Stop>>(at: [f32; 2], stops: impl IntoIterator<Item = C>) -> Self {
        Self::Turning { at, stops: run(stops) }
    }

    /// A picture whose point `focus`, in shares of it, stays in view when it is cut.
    pub const fn picture(picture: Picture, focus: [f32; 2]) -> Self {
        Self::Picture { picture, fit: Fit::Cover, focus: Some(focus) }
    }
}

fn run<C: Into<Stop>>(stops: impl IntoIterator<Item = C>) -> Vec<Stop> {
    let mut stops: Vec<Stop> = stops.into_iter().map(Into::into).collect();
    let last = stops.len().saturating_sub(1).max(1);
    for (at, own) in stops.iter_mut().enumerate().filter(|(_, own)| own.at.is_nan()) {
        #[expect(clippy::cast_precision_loss, reason = "a few colours")]
        let share = at as f32 / last as f32;
        own.at = share;
    }
    stops
}

impl<C: Into<Color>> From<(f32, C)> for Stop {
    fn from((at, color): (f32, C)) -> Self {
        Self { at, color: color.into() }
    }
}

/// Where a colour stands that says nothing about it, until all of them are known ([`run`]).
const BY_ITSELF: f32 = f32::NAN;

impl From<Color> for Stop {
    fn from(color: Color) -> Self {
        Self { at: BY_ITSELF, color }
    }
}

impl From<Tone> for Stop {
    fn from(tone: Tone) -> Self {
        Self { at: BY_ITSELF, color: tone.into() }
    }
}

/// A colour of a fill that runs, at a share of its way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stop {
    pub at: f32,
    pub color: Color,
}

/// How a picture stands in a room of another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    /// It fills the room, and what does not fit is cut.
    #[default]
    Cover,
    /// It is there whole.
    Whole,
    /// It fills the room and loses its shape.
    Stretch,
}
