use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Space, Spread, Tone};

use super::{Example, example};
use crate::view::{Alive, Hover, Painted, Roomed, View, column, row, share, small, within};

/// A bar for each of a few numbers with its name under it, as wide as its room:
/// `bars([("Mon", 3.0), ("Tue", 8.0)])`. The number stands over the bar the pointer is on.
#[track_caller]
pub fn bars<N: Into<String>>(own: impl IntoIterator<Item = (N, f32)>) -> View {
    const HIGH: f32 = 112.0;
    let all: Vec<(String, f32)> = own.into_iter().map(|(name, own)| (name.into(), own)).collect();
    let most = all.iter().map(|own| own.1).fold(f32::MIN_POSITIVE, f32::max);
    let one = |(name, own): (String, f32)| {
        let group = format!("bar {name}");
        let number = crate::words::decimal(own.into(), usize::from(own.fract().abs() > 0.05));
        let number = small(number).number().hidden().when(within(&group, Hover), Painted::shown);
        let bar = column(())
            .height((own / most).clamp(0.0, 1.0) * HIGH)
            .corners(Corners::Points([4.0, 4.0, 0.0, 0.0]))
            .fill(Color::INK)
            .opacity(0.75)
            .when(within(&group, Hover), |own| own.opacity(1.0))
            .eases(120);
        let bar = column((number.stands(Align::Center).ink(Color::Text), bar))
            .gap(4.0)
            .spread(Spread::End);
        let bar = bar.height(HIGH + 24.0).width(share(1.0)).max_width(36.0);
        column((bar, small(name).ink(Color::Muted).one_line()))
            .gap(Space::Tiny)
            .align(Align::Center)
            .group(group)
            .grow()
    };
    row(all.into_iter().map(one).collect::<Vec<_>>()).gap(Space::Small).ink(Tone::Accent)
}

pub(super) fn examples() -> Vec<Example> {
    let days = [("Mon", 3.0), ("Tue", 8.0), ("Wed", 5.0), ("Thu", 0.0), ("Fri", 12.0)];
    vec![example("clips a day", bars(days))]
}
