use backspin_contract::drawing::Color;
use backspin_contract::view::{Pads, Sides, Space};

use crate::view::{Painted, Roomed, View, row, small, stack};

/// Keys as they look on a keyboard: `keycaps("Ctrl+Shift+R")`.
#[track_caller]
pub fn keycaps(keys: impl AsRef<str>) -> View {
    let cap = |name: &str| {
        // The thicker foot is what makes it a key.
        let edge = Sides { bottom: 2.0, ..Sides::from(1.0) };
        stack(small(name.trim().to_owned()).one_line())
            .pad(Pads::of(6.0, 1.0))
            .min_width(22.0)
            .fill(Color::CONTROL)
            .edge(edge, Color::EDGE)
            .corners(4.0)
    };
    row(keys.as_ref().split('+').map(cap).collect::<Vec<_>>()).gap(Space::Tiny)
}
