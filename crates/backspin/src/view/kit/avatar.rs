use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Picture, Tone};

use super::{Example, example};
use crate::view::{Painted, View, column, letters, picture, stack};

/// The face of somebody, or the first letters of the name without a picture: `avatar("Ahri", None)`.
/// `.size(48.0)` makes it larger.
#[track_caller]
pub fn avatar(name: impl Into<String>, face: impl Into<Option<Picture>>) -> View {
    let name = name.into();
    let face = face.into().unwrap_or_else(|| letters(name.clone()));
    picture(face).size(36.0).round().hint(name)
}

/// An [`avatar`] of 36 points with a dot that says how somebody is: here, away, in a match.
#[track_caller]
pub fn presence(name: impl Into<String>, face: impl Into<Option<Picture>>, tone: Tone) -> View {
    let dot = column(()).size(12.0).corners(Corners::Round).fill(tone).edge(2.0, Color::Surface);
    stack((avatar(name, face), dot.at(1.0, 1.0).shift(2.0, 2.0))).size(36.0)
}

pub(super) fn examples() -> Vec<Example> {
    vec![
        example("without a picture", avatar("Miss Fortune", None)),
        example("in a match", presence("Lee Sin", None, Tone::Good)),
    ]
}
