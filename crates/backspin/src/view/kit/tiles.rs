use backspin_contract::drawing::Color;
use backspin_contract::view::{Corners, Icon, Space, Tone, Walk};

use crate::state::Bind;
use crate::view::{
    Alive, Checked, Disabled, Hover, IntoView, Painted, Pressed, Roomed, View, column, grid, icon,
    label, pickable, row, small, spacer, walk, within,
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
pub fn tiles(value: &impl Bind<usize>, tiles: impl IntoIterator<Item = Tile>) -> View {
    let now = value.bound();
    let pickable_tile = |(at, tile): (usize, Tile)| {
        let value = value.clone();
        tile.view(at == now).on_click(move || value.put(at)).key(at)
    };
    let tiles: Vec<View> = tiles.into_iter().enumerate().map(pickable_tile).collect();
    walk(Walk::Both, grid(1, tiles).cells_from(190.0))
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
    pub fn line(mut self, words: impl Into<String>) -> Self {
        self.line = words.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Anything else in it, at its foot: a picture, a chip.
    pub fn more(mut self, view: impl IntoView) -> Self {
        self.more = Some(view.into_view());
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
        let tile = pickable(self.title, is_picked, face)
            .group(group)
            .when(Hover, |look| look.fill([Color::Surface, Color::HOVER]))
            .when(Pressed, |look| look.fill([Color::Surface, Color::PRESSED]))
            .when(Checked, |look| look.edge(2.0, Tone::Accent))
            .when(Disabled, |look| look.opacity(0.5))
            .eases(120);
        if self.because.is_empty() { tile } else { tile.disabled(self.because) }
    }
}
