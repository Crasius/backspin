use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Align, Tone};

use crate::view::{Area, Painted, Read, View, drawing, stack, text, value};

/// How far something is, from 0 to 1, as a ring around its number: `ring("Uploaded", 0.72)`. It
/// runs to a new number. `.ink(Tone::Good)` gives it another colour.
#[track_caller]
pub fn ring(name: impl Into<String>, part: f32) -> View {
    let name = name.into();
    let part = value(format!("ring {name}"), f64::from(part) * 100.0, 0.0..=100.0).eases(240);
    let line = |area: Area| area.ring([32.0; 2], (28.0, 28.0), (0.0, 360.0)).round_ends();
    let dial = drawing(Drawing::new(64.0, 64.0))
        .area("groove", |area| line(area).edge(6.0, Color::Line))
        .area("part", |area| line(area).edge(6.0, Color::INK).trim(0.0, part.over(0.0, 1.0)))
        .size(64.0);
    let number = text(part.says("{} %")).number().ink(Color::Text).align(Align::Center);
    stack((dial, number)).size(64.0).hint(name).ink(Tone::Accent)
}
