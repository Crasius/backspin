use backspin_contract::drawing::{Color, Drawing};
use backspin_contract::view::{Fill, Tone};

use super::{Example, example};
use crate::view::{Painted, Path, View, drawing, path};

/// The run of a few numbers without a word, as wide as its room: `spark([3.0, 8.0, 5.0])`. For
/// numbers one reads there is [`chart`](super::chart).
#[track_caller]
pub fn spark(points: impl IntoIterator<Item = f32>) -> View {
    let points: Vec<f32> = points.into_iter().collect();
    let ends = ends(points.iter().copied());
    drawing(Drawing::new(1.0, 1.0))
        .spread_out()
        .area("under", |own| own.path(under(&points, ends)).fill(shade(Color::INK)))
        .area("line", |own| own.path(line(&points, ends)).edge(1.5, Color::INK).round_ends())
        .height(32.0)
        .ink(Tone::Accent)
}

/// The least and the most of some numbers.
pub(super) fn ends(all: impl Iterator<Item = f32>) -> [f32; 2] {
    all.filter(|own| own.is_finite())
        .fold([f32::INFINITY, f32::NEG_INFINITY], |ends, own| [ends[0].min(own), ends[1].max(own)])
}

/// Where the number at the place `at` stands in a room of one by one.
pub(super) fn place(at: usize, points: &[f32], [least, most]: [f32; 2]) -> [f32; 2] {
    #[expect(clippy::cast_precision_loss, reason = "a chart has a few hundred points")]
    let across = at as f32 / points.len().saturating_sub(1).max(1) as f32;
    let own = points.get(at).copied().filter(|own| own.is_finite()).unwrap_or(least);
    let long = most - least;
    // A line that never changes runs through the middle.
    [across, if long > 0.0 { 1.0 - (own - least) / long } else { 0.5 }]
}

pub(super) fn line(points: &[f32], ends: [f32; 2]) -> Path {
    let all = (1..points.len()).map(|at| place(at, points, ends));
    path(place(0, points, ends)).lines(all)
}

/// The room between the line and the foot.
pub(super) fn under(points: &[f32], ends: [f32; 2]) -> Path {
    line(points, ends).line([1.0, 1.0]).line([0.0, 1.0]).close()
}

pub(super) fn shade(color: Color) -> Fill {
    Fill::along(90.0, [(0.0, color.faded(0.28)), (1.0, color.faded(0.0))])
}

pub(super) fn examples() -> Vec<Example> {
    vec![
        example("a week", spark([3.0, 8.0, 5.0, 9.0, 12.0, 7.0, 14.0])),
        example("always the same", spark([4.0, 4.0, 4.0]).ink(Tone::Neutral)),
    ]
}
