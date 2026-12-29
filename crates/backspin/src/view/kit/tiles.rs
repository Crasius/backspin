use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Icon, Space, Tone, Walk};

use super::{Example, example};
use crate::state::Bind;
use crate::view::{
    Alive, Checked, Disabled, Hover, IntoView, Painted, Pressed, Roomed, View, column, grid, icon,
    label, local, pickable, row, small, spacer, walk, within,
};

/// A few ways side by side, each a tile with words, of which one is picked:
///
/// ```ignore
/// tiles(&self.quality, [
///     tile("Small").line("Half the size, for the internet").icon(Icon::GLOBE),
///     tile("Original").line("As it was recorded"),
/// ])
/// ```
///
/// They stand under each other where the room is narrow. Tab stops at the picked one, and the arrows
/// go to the others.
#[track_caller]
pub fn tiles(value: &impl Bind<usize>, own: impl IntoIterator<Item = Tile>) -> View {
    let now = value.bound();
    let one = |(at, own): (usize, Tile)| {
        let value = value.clone();
        let view = own.view(at == now).on_click(move || value.put(at));
        view.key(at)
    };
    let all: Vec<View> = own.into_iter().enumerate().map(one).collect();
    walk(Walk::Both, grid(1, all).cells_from(190.0))
}

/// One of [`tiles`].
pub fn tile(title: impl Into<String>) -> Tile {
    Tile {
        title: title.into(),
        line: String::new(),
        icon: None,
        more: None,
        because: String::new(),
    }
}

/// See [`tile`].
#[must_use = "it stands in `tiles(..)`"]
pub struct Tile {
    title: String,
    line: String,
    icon: Option<Icon>,
    more: Option<View>,
    because: String,
}

impl Tile {
    /// What it means, in a few words.
    pub fn line(mut self, own: impl Into<String>) -> Self {
        self.line = own.into();
        self
    }

    pub fn icon(mut self, own: Icon) -> Self {
        self.icon = Some(own);
        self
    }

    /// Anything else in it, at its foot: a picture, a chip.
    pub fn more(mut self, own: impl IntoView) -> Self {
        self.more = Some(own.into_view());
        self
    }

    /// Cannot be picked, and says why.
    pub fn disabled(mut self, because: impl Into<String>) -> Self {
        self.because = because.into();
        self
    }

    #[track_caller]
    fn view(self, is_picked: bool) -> View {
        let group = format!("tile {}", self.title);
        let tick = icon(Icon::CHECK_CIRCLE).size(18.0).ink(Tone::Accent);
        let tick = tick.hidden().when(within(&group, Checked), Painted::shown);
        let head = row((self.icon.map(icon), label(self.title.clone()), spacer(), tick));
        let line = (!self.line.is_empty()).then(|| small(self.line).muted());
        let face = column((head.gap(Space::Small), line, self.more))
            .gap(Space::Tiny)
            .pad(Space::Medium)
            .corners(Corners::Card)
            .fill(Color::Surface)
            .edge(1.0, Color::EDGE);
        let own = pickable(self.title, is_picked, face)
            .group(group)
            .when(Hover, |own| own.fill([Color::Surface, Color::HOVER]))
            .when(Pressed, |own| own.fill([Color::Surface, Color::PRESSED]))
            .when(Checked, |own| own.edge(2.0, Tone::Accent))
            .when(Disabled, |own| own.opacity(0.5))
            .eases(120);
        if self.because.is_empty() { own } else { own.disabled(self.because) }
    }
}

pub(super) fn examples() -> Vec<Example> {
    let quality = local("quality", 1);
    let all = [
        tile("Small").line("Half the size, for the internet").icon(Icon::GLOBE),
        tile("Original").line("As it was recorded").icon(Icon::FILM_STRIP),
        tile("4K").line("For a large screen").disabled("Your graphics card cannot do that"),
    ];
    vec![example("one of three", tiles(&quality, all))]
}
