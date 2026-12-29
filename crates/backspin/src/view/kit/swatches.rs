use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Space, Tone, Walk};

use super::{Example, example};
use crate::state::Bind;
use crate::view::{Alive, Checked, Hover, Painted, View, column, local, pickable, walk};

/// One of a few colours, each with its name: `swatches(&self.color, [("Red", RED), ("Blue", BLUE)])`.
#[track_caller]
pub fn swatches<N, C>(value: &impl Bind<usize>, own: impl IntoIterator<Item = (N, C)>) -> View
where
    N: Into<String>,
    C: Into<Color>,
{
    let now = value.bound();
    let one = |(at, (name, color)): (usize, (N, C))| {
        let (name, value) = (name.into(), value.clone());
        let color = column(()).size(22.0).corners(Corners::Round).fill(color.into());
        // Room for its ring, so that nothing moves when it is picked.
        let face = column(color).pad(4.0).corners(Corners::Round);
        pickable(name.clone(), at == now, face)
            .when(Hover, |own| own.edge(2.0, Color::EDGE))
            .when(Checked, |own| own.edge(2.0, Tone::Accent))
            .eases(120)
            .hint(name)
            .key(at)
            .on_click(move || value.put(at))
    };
    let all: Vec<View> = own.into_iter().enumerate().map(one).collect();
    walk(Walk::Across, all).gap(Space::Tiny)
}

pub(super) fn examples() -> Vec<Example> {
    let color = local("color", 1);
    let all = [
        ("Red", Color::Rgba(229, 72, 77, 255)),
        ("Orange", Color::Rgba(247, 107, 21, 255)),
        ("Green", Color::Rgba(48, 164, 108, 255)),
        ("Blue", Color::Rgba(0, 144, 255, 255)),
    ];
    vec![example("four colours", swatches(&color, all))]
}
