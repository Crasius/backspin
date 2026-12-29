use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Icon, Tone};

use super::{Example, example};
use crate::view::{IntoView, Painted, View, column, icon, share, stack};

/// Things at their place along a line, from 0 at its start to 1 at its end: the kills of a match, the
/// rounds of a map. `track(kills.map(|own| (own.at / length, icon(Icon::SKULL).hint(own.words))))`.
///
/// Whatever stands there does what it does elsewhere: a tip, a click, a menu.
#[track_caller]
pub fn track<V: IntoView>(own: impl IntoIterator<Item = (f32, V)>) -> View {
    let line = column(()).height(3.0).width(share(1.0)).corners(Corners::Round).fill(Color::Line);
    let one = |(at, own): (f32, V)| own.into_view().at(at.clamp(0.0, 1.0), 0.5);
    let all = std::iter::once(line.at(0.0, 0.5)).chain(own.into_iter().map(one));
    stack(all.collect::<Vec<_>>()).height(28.0)
}

pub(super) fn examples() -> Vec<Example> {
    let kill = |words: &str| icon(Icon::CROSSHAIR).size(18.0).ink(Tone::Accent).hint(words);
    let round = [(0.12, kill("First blood")), (0.48, kill("Double kill")), (0.9, kill("Ace"))];
    vec![example("three kills", track(round))]
}
