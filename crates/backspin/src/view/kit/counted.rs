use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Icon, Pads, Tone};

use super::{Example, example};
use crate::view::{Alive, IntoView, Painted, Roomed, View, button, small, stack};

/// Something with how many new ones there are on its corner, `99+` from a hundred on, and as it is
/// without any: `counted(button("").icon(Icon::USERS), self.waiting.get())`.
#[track_caller]
pub fn counted(own: impl IntoView, count: usize) -> View {
    let words = if count > 99 { "99+".to_owned() } else { count.to_string() };
    let number = small(words).number().ink(Color::ON_ACCENT).align(Align::Center);
    let dot = stack(number)
        .pad(Pads::of(5.0, 0.0))
        .min_width(18.0)
        .height(18.0)
        .corners(Corners::Round)
        .fill(Tone::Accent)
        .at(1.0, 0.0)
        .shift(7.0, -7.0)
        .appears(160, |own| own.scale(0.0));
    stack((own.into_view(), (count > 0).then_some(dot)))
}

pub(super) fn examples() -> Vec<Example> {
    let one = || button("").icon(Icon::USERS).hint("Friends").on_click(|| ());
    vec![
        example("three", counted(one(), 3)),
        example("very many", counted(one(), 240)),
        example("none", counted(one(), 0)),
    ]
}
