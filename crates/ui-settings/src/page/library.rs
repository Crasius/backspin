//! The library's clips as the page holds them: the overlay page's backdrop picks among them
//! (`crate::ui::bind::backdrop`), and each game's newest one gives the still the Sharper regions
//! board and a game's overlay page show (`crate::ui::art`). The library's wall also hands back the
//! tile size its Ctrl+wheel and keys chose.

use bsp_model::settings::TileSize;
use bsp_store::library::picture;

use super::SettingsPage;
use crate::logic::backdrop::LibraryClip;
use crate::logic::fields::Field;
use crate::save::When;

/// Takes `clips` as the library holds them now.
pub(super) fn set(page: &mut SettingsPage, clips: Vec<LibraryClip>) {
    let pictures = clips
        .iter()
        .map(|clip| (clip.game.clone(), clip.created, picture::picture_path(&clip.video)));
    page.art.set_stills(pictures);
    page.backdrop.clips = clips;
}

/// The wall's tile size, as the Tile size row would set it.
pub(super) fn set_tile_size(page: &mut SettingsPage, size: TileSize, now: f64) {
    if page.draft.library.tile_size != size {
        page.draft.library.tile_size = size;
        page.commit(Field::TileSize, When::Now, now);
    }
}

/// Whether a match stands in one line, as its row would set it.
pub(super) fn set_match_line(page: &mut SettingsPage, on: bool, now: f64) {
    if page.draft.library.match_line != on {
        page.draft.library.match_line = on;
        page.commit(Field::MatchLine, When::Now, now);
    }
}
