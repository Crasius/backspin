use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Space, Tone};

use super::{Example, example};
use crate::view::{Painted, Roomed, View, column, label, row, small, wrap};

/// What a whole is made of, as one bar with its words under it:
/// `shares([("Won", 14.0, Tone::Good), ("Lost", 6.0, Tone::Bad)])`.
#[track_caller]
pub fn shares<N, C>(own: impl IntoIterator<Item = (N, f32, C)>) -> View
where
    N: Into<String>,
    C: Into<Color>,
{
    let all = own.into_iter().filter(|own| own.1 > 0.0);
    let all: Vec<(String, f32, Color)> =
        all.map(|(name, own, color)| (name.into(), own, color.into())).collect();
    let part =
        |(_, own, color): &(String, f32, Color)| column(()).height(10.0).grow_by(*own).fill(*color);
    let word = |(name, own, color): &(String, f32, Color)| {
        let number = crate::words::decimal((*own).into(), usize::from(own.fract().abs() > 0.05));
        let dot = column(()).size(8.0).corners(Corners::Round).fill(*color);
        row((dot, label(number).number(), small(name.clone()).muted())).gap(6.0)
    };
    let bar = row(all.iter().map(part).collect::<Vec<_>>()).gap(2.0);
    let words = wrap(all.iter().map(word).collect::<Vec<_>>()).gap(Space::Medium);
    column((bar.corners(Corners::Round).cuts(), words)).gap(Space::Small)
}

pub(super) fn examples() -> Vec<Example> {
    let games =
        [("Won", 14.0, Tone::Good), ("Lost", 6.0, Tone::Bad), ("Drawn", 1.0, Tone::Neutral)];
    vec![example("three parts", shares(games)), example("only one", shares([games[0]]))]
}
