use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Letters, Pads, Tone};

use crate::view::{Alive, IntoView, Painted, Roomed, View, row, stack, text};

/// Something with how many new ones there are on its corner, `99+` from a hundred on, and as it is
/// without any: `counted(button("").icon(Icon::USERS), self.waiting.get())`.
#[track_caller]
pub fn counted(view: impl IntoView, count: usize) -> View {
    let words = if count > 99 { "99+".to_owned() } else { count.to_string() };
    // A longer number grows away from the thing, so that it is still seen.
    let beyond = [7.0, 12.0, 18.0][words.len().clamp(1, 3) - 1];
    let letters = Letters::default().size(11.0).weight(600);
    let number = text(words).number().letters(letters).ink(Color::ON_ACCENT);
    let dot = stack(number.align(Align::Center))
        .pad(Pads::of(5.0, 0.0))
        .min_width(18.0)
        .height(18.0)
        .corners(Corners::Round)
        .fill(Tone::Accent)
        .at(1.0, 0.0)
        .shift(beyond, -7.0)
        .appears(160, |look| look.scale(0.0));
    // A row is as wide as what stands in it, so the corner is that of the thing.
    row(stack((view.into_view(), (count > 0).then_some(dot))))
}
