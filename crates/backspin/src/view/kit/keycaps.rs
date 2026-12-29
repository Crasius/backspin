use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Pads, Sides, Space};

use super::{Example, example};
use crate::view::{Painted, Roomed, View, row, small, stack};

/// Keys as they look on a keyboard: `keycaps("Ctrl+Shift+R")`.
#[track_caller]
pub fn keycaps(own: impl AsRef<str>) -> View {
    let cap = |name: &str| {
        // The thicker foot is what makes it a key.
        let edge = Sides { bottom: 2.0, ..Sides::from(1.0) };
        stack(small(name.trim().to_owned()).one_line())
            .pad(Pads::of(6.0, 1.0))
            .min_width(22.0)
            .fill(Color::CONTROL)
            .edge(edge, Color::EDGE)
            .corners(Corners::Points([4.0; 4]))
    };
    row(own.as_ref().split('+').map(cap).collect::<Vec<_>>()).gap(Space::Tiny)
}

pub(super) fn examples() -> Vec<Example> {
    vec![example("three keys", keycaps("Ctrl+Shift+R")), example("one", keycaps("F9"))]
}
