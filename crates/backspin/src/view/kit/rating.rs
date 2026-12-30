use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Tone, Turn};

use crate::state::Bind;
use crate::view::{Alive, Disabled, Painted, Read, View, drawing, range, row};

/// How many of a few stars: `rating("How good was it?", &self.stars, 5)`. A click and a drag over
/// them set it, the arrows step, and Home takes them all back.
///
/// It is one control, so a screen reader says `4 of 5` and Tab passes it once.
#[track_caller]
pub fn rating(name: impl Into<String>, value: &impl Bind<f64>, most: u16) -> View<f64> {
    range(name, value, 0.0..=f64::from(most)).step(1.0).by(Turn::Cells(most)).face(|at| {
        let star = |place: u16| {
            let lit = f32::from(place);
            // Each grows as the hand comes over it, without an answer of the add-on.
            let [seen, large] = [0.0, 0.6].map(|least| at.along([(lit - 1.0, least), (lit, 1.0)]));
            drawing(Drawing::new(24.0, 24.0))
                .area("empty", |area| area.polygon(corners()).fill(Color::Line))
                .area("full", |area| {
                    area.polygon(corners()).fill(Tone::Warning).opacity(seen).scale(large)
                })
                .size(22.0)
        };
        row((1..=most).map(star).collect::<Vec<_>>())
            .gap(4.0)
            .when(Disabled, |look| look.opacity(0.5))
    })
}

/// The ten corners of a star in 24 by 24, the first at the top.
fn corners() -> Vec<[f32; 2]> {
    let corner = |at: u8| {
        let reach: f32 = if at.is_multiple_of(2) { 11.0 } else { 4.8 };
        let (across, up) = (f32::from(at) * 36.0).to_radians().sin_cos();
        [reach.mul_add(across, 12.0), reach.mul_add(-up, 13.0)]
    };
    (0..10).map(corner).collect()
}
