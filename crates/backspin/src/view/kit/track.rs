use backspin_contract::drawing::Color;
use backspin_contract::view::Corners;

use crate::view::{IntoView, Painted, View, column, share, stack};

/// Things at their place along a line, from 0 at its start to 1 at its end: the kills of a match, the
/// rounds of a map. `track(kills.map(|kill| (kill.at / length, icon(Icon::SKULL).hint(kill.words))))`.
///
/// Whatever stands there does what it does elsewhere: a tip, a click, a menu.
#[track_caller]
pub fn track<V: IntoView>(marks: impl IntoIterator<Item = (f32, V)>) -> View {
    let line = column(()).height(3.0).width(share(1.0)).corners(Corners::Round).fill(Color::Line);
    let placed = |(share, mark): (f32, V)| mark.into_view().at(share.clamp(0.0, 1.0), 0.5);
    let marks = marks.into_iter().map(placed);
    stack(std::iter::once(line.at(0.0, 0.5)).chain(marks).collect::<Vec<_>>()).height(28.0)
}
