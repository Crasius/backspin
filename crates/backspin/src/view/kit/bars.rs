use backspin_contract::drawing::Color;
use backspin_contract::view::{Align, Corners, Space, Spread, Tone};

use crate::view::{Alive, Hover, Painted, Roomed, View, column, row, share, small, within};

/// A bar for each of a few numbers with its name under it, as wide as its room:
/// `bars([("Mon", 3.0), ("Tue", 8.0)])`. The number stands over the bar the pointer is on.
#[track_caller]
pub fn bars<N: Into<String>>(values: impl IntoIterator<Item = (N, f32)>) -> View {
    const HIGH: f32 = 112.0;
    let values: Vec<(String, f32)> =
        values.into_iter().map(|(name, value)| (name.into(), value)).collect();
    let most = values.iter().map(|(_, value)| *value).fold(f32::MIN_POSITIVE, f32::max);
    let named_bar = |(name, value): (String, f32)| {
        let group = format!("bar {name}");
        let number = crate::words::decimal(value.into(), usize::from(value.fract().abs() > 0.05));
        let number = small(number).number().hidden().when(within(&group, Hover), Painted::shown);
        let bar = column(())
            .height((value / most).clamp(0.0, 1.0) * HIGH)
            .corners(Corners::Points([4.0, 4.0, 0.0, 0.0]))
            .fill(Color::INK)
            .opacity(0.75)
            .when(within(&group, Hover), |look| look.opacity(1.0))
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
    row(values.into_iter().map(named_bar).collect::<Vec<_>>()).gap(Space::Small).ink(Tone::Accent)
}
