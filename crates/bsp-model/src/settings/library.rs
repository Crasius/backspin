//! The library's own choices (General > Library): the big best clip of each day, what a tile
//! plays on hover, the sort order and the tiles' size. The app reads them; the recorder never
//! does.

use bsp_i18n::t;
use serde::{Deserialize, Serialize};

/// What a library tile plays while the pointer rests on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoverPreview {
    /// Nothing; the tile shows its picture.
    Off,
    /// Only the moments, cut hard (`clip::preview::hover_pieces`).
    #[default]
    Moments,
    /// The whole clip from its start.
    WholeClip,
}

impl HoverPreview {
    pub const ALL: [Self; 3] = [Self::Off, Self::Moments, Self::WholeClip];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => t!("library.preview.off"),
            Self::Moments => t!("library.preview.moments"),
            Self::WholeClip => t!("library.preview.whole"),
        }
    }
}

/// The order of the library's days and of the clips in each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySort {
    #[default]
    NewestFirst,
    OldestFirst,
}

impl LibrarySort {
    pub const ALL: [Self; 2] = [Self::NewestFirst, Self::OldestFirst];

    pub fn label(self) -> &'static str {
        match self {
            Self::NewestFirst => t!("library.sort.newest"),
            Self::OldestFirst => t!("library.sort.oldest"),
        }
    }
}

/// What the wall's headings stand for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryGroups {
    /// Each match an add-on knows; the other clips by their day.
    #[default]
    Match,
    Day,
}

impl LibraryGroups {
    pub const ALL: [Self; 2] = [Self::Match, Self::Day];

    pub fn label(self) -> &'static str {
        match self {
            Self::Match => t!("library.groups.match"),
            Self::Day => t!("library.groups.day"),
        }
    }
}

/// How big the wall's tiles are: fewer and larger or more and smaller clips a row. Medium is the
/// default; the library turns each step into its column rule (`ui_library::ui::layout::columns`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileSize {
    Smallest,
    Small,
    #[default]
    Medium,
    Large,
    Largest,
}

impl TileSize {
    pub const ALL: [Self; 5] =
        [Self::Smallest, Self::Small, Self::Medium, Self::Large, Self::Largest];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smallest => t!("library.tiles.smallest"),
            Self::Small => t!("library.tiles.small"),
            Self::Medium => t!("library.tiles.medium"),
            Self::Large => t!("library.tiles.large"),
            Self::Largest => t!("library.tiles.largest"),
        }
    }

    /// The size `steps` larger (negative: smaller), held at the ends.
    #[must_use]
    pub fn stepped(self, steps: i32) -> Self {
        let at = Self::ALL.iter().position(|size| *size == self).unwrap_or(2);
        let last = Self::ALL.len() - 1;
        let to = if steps >= 0 {
            at.saturating_add(usize::try_from(steps).unwrap_or(last)).min(last)
        } else {
            at.saturating_sub(usize::try_from(steps.unsigned_abs()).unwrap_or(last))
        };
        Self::ALL[to]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibrarySettings {
    /// "Show the best clip of each day big": a day with at least three clips opens with its best
    /// one as a 2x2 tile.
    pub best_clip_big: bool,
    pub hover_preview: HoverPreview,
    pub sort: LibrarySort,
    /// "Group by".
    pub groups: LibraryGroups,
    /// "Matches in one line": a match's clips stand in one row that moves sideways.
    pub match_line: bool,
    /// "Tile size"; Ctrl+wheel and Ctrl+Plus/Minus over the wall step it too.
    pub tile_size: TileSize,
}

impl Default for LibrarySettings {
    fn default() -> Self {
        Self {
            best_clip_big: true,
            hover_preview: HoverPreview::Moments,
            sort: LibrarySort::NewestFirst,
            groups: LibraryGroups::Match,
            match_line: false,
            tile_size: TileSize::Medium,
        }
    }
}
