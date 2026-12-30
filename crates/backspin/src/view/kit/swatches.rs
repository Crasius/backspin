use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Space, Tone, Walk};

use crate::state::Bind;
use crate::view::{Alive, Checked, Hover, Painted, View, column, pickable, walk};

/// One of a few colours, each with its name: `swatches(&self.color, [("Red", RED), ("Blue", BLUE)])`.
#[track_caller]
pub fn swatches<N, C>(value: &impl Bind<usize>, colors: impl IntoIterator<Item = (N, C)>) -> View
where
    N: Into<String>,
    C: Into<Color>,
{
    let now = value.bound();
    let swatch = |(at, (name, color)): (usize, (N, C))| {
        let (name, value) = (name.into(), value.clone());
        let color = column(()).size(22.0).corners(Corners::Round).fill(color.into());
        // Room for its ring, so that nothing moves when it is picked.
        let face = column(color).pad(4.0).corners(Corners::Round);
        pickable(name.clone(), at == now, face)
            .when(Hover, |look| look.edge(2.0, Color::EDGE))
            .when(Checked, |look| look.edge(2.0, Tone::Accent))
            .eases(120)
            .hint(name)
            .key(at)
            .on_click(move || value.put(at))
    };
    let swatches: Vec<View> = colors.into_iter().enumerate().map(swatch).collect();
    walk(Walk::Across, swatches).gap(Space::Tiny)
}
