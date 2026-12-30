//! The library's clips as the page holds them: the overlay page's backdrop picks among them
//! (`crate::ui::bind::backdrop`), and each game's newest one gives the still the Sharper regions
//! board and a game's overlay page show (`crate::ui::art`). The library's wall also hands back the
//! tile size its Ctrl+wheel and keys chose. And what of all the page asked for is still on its way.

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

/// Whether something the page asked for is still on its way (`SettingsPage::is_loading`).
pub(super) fn is_loading(page: &SettingsPage) -> bool {
    page.art.is_loading()
        || page.game_settings.is_reading()
        || page.backdrop.is_loading()
        || page.free.is_reading()
        || page.ssd.is_checking()
        || page.playback.is_asking()
        || page.view.export.folder.is_busy()
}
