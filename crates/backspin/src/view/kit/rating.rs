use backspin_contract::drawing::Color;
use backspin_contract::view::{Icon, Tone, Turn};

use super::{Example, example};
use crate::state::Bind;
use crate::view::{Alive, Disabled, Painted, Read, View, icon, local, range, row, stack};

/// How many of a few stars: `rating("How good was it?", &self.stars, 5)`. A click and a drag over
/// them set it, the arrows step, and Home takes them all back.
///
/// It is one control, so a screen reader says `4 of 5` and Tab passes it once.
#[track_caller]
pub fn rating(name: impl Into<String>, value: &impl Bind<f64>, most: u16) -> View<f64> {
    range(name, value, 0.0..=f64::from(most)).step(1.0).by(Turn::Cells(most)).face(|at| {
        let star = |place: u16| {
            let lit = f32::from(place);
            let full = icon(Icon::STAR).size(22.0).ink(Tone::Warning);
            stack((
                icon(Icon::STAR).size(22.0).ink(Color::Line),
                // Each grows as the hand comes over it, without an answer of the add-on.
                full.opacity(at.along([(lit - 1.0, 0.0), (lit, 1.0)]))
                    .scale(at.along([(lit - 1.0, 0.6), (lit, 1.0)])),
            ))
        };
        row((1..=most).map(star).collect::<Vec<_>>())
            .gap(4.0)
            .when(Disabled, |own| own.opacity(0.5))
    })
}

pub(super) fn examples() -> Vec<Example> {
    let stars = local("stars", 3.0);
    vec![
        example("three of five", rating("How good was it?", &stars, 5)),
        example("cannot be used", rating("How good was it?", &4.0, 5).disabled("Already sent")),
    ]
}
