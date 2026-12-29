use std::ops::RangeInclusive;

use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Align, Tone, Turn};

use super::{Example, example};
use crate::state::Bind;
use crate::view::{
    Alive, Disabled, FocusSeen, Hover, Painted, Read, View, column, drawing, label, local, range,
    text,
};

/// From its least to its most it turns so far to either side of the top, in degrees.
const SIDE: f32 = 135.0;

/// A knob: a drag up or the wheel turns it, the arrows step, and it says its number.
/// `knob("Gain", &self.gain, 0.0..=100.0)`; behind it go `.on_change(..)` and `.disabled(..)`.
#[track_caller]
pub fn knob(
    name: impl Into<String>,
    value: &impl Bind<f64>,
    within: RangeInclusive<f64>,
) -> View<f64> {
    let name = name.into();
    let words = name.clone();
    range(name, value, within).by(Turn::Drag(140.0)).face(move |at| {
        let dial = drawing(Drawing::new(64.0, 64.0))
            .area("groove", |own| arc(own).edge(5.0, Color::Line))
            .area("part", |own| arc(own).edge(5.0, Tone::Accent).trim(0.0, at.over(0.0, 1.0)))
            .area("cap", |own| {
                own.circle([32.0, 32.0], 20.0)
                    .fill(Color::CONTROL)
                    .edge(1.0, Color::EDGE)
                    .turn(at.over(-SIDE, SIDE))
                    .draws(Drawing::new(64.0, 64.0).line(
                        vec![[32.0, 14.0], [32.0, 22.0]],
                        2.5,
                        Color::Text,
                    ))
            })
            .size(64.0);
        column((label(words), dial, text(at.says("{}")).number()))
            .align(Align::Center)
            .gap(4.0)
            .when(Hover | FocusSeen, |own| own.ink(Color::Text))
            .when(Disabled, |own| own.opacity(0.5))
    })
}

/// The way around the cap, open at the foot.
fn arc(own: crate::view::Area) -> crate::view::Area {
    own.ring([32.0, 32.0], (26.0, 26.0), (-SIDE, SIDE)).round_ends()
}

pub(super) fn examples() -> Vec<Example> {
    let gain = local("gain", 40.0);
    vec![
        example("a number", knob("Gain", &gain, 0.0..=100.0)),
        example("cannot be used", knob("Echo", &10.0, 0.0..=100.0).disabled("No microphone")),
    ]
}
