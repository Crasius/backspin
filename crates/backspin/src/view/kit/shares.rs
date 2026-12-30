use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Space};

use crate::view::{Painted, Roomed, View, column, label, row, small, wrap};

/// What a whole is made of, as one bar with its words under it:
/// `shares([("Won", 14.0, Tone::Good), ("Lost", 6.0, Tone::Bad)])`.
#[track_caller]
pub fn shares<N, C>(parts: impl IntoIterator<Item = (N, f32, C)>) -> View
where
    N: Into<String>,
    C: Into<Color>,
{
    let parts = parts.into_iter().filter(|(_, value, _)| *value > 0.0);
    let parts: Vec<(String, f32, Color)> =
        parts.map(|(name, value, color)| (name.into(), value, color.into())).collect();
    let piece = |(_, value, color): &(String, f32, Color)| {
        column(()).height(10.0).grow_by(*value).fill(*color)
    };
    let legend = |(name, value, color): &(String, f32, Color)| {
        let number =
            crate::words::decimal((*value).into(), usize::from(value.fract().abs() > 0.05));
        let dot = column(()).size(8.0).corners(Corners::Round).fill(*color);
        row((dot, label(number).number(), small(name.clone()).muted())).gap(6.0)
    };
    let bar = row(parts.iter().map(piece).collect::<Vec<_>>()).gap(2.0);
    let words = wrap(parts.iter().map(legend).collect::<Vec<_>>()).gap(Space::Medium);
    column((bar.corners(Corners::Round).cuts(), words)).gap(Space::Small)
}
