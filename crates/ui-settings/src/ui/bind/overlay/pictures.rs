//! The files of the pictures in the looks of the settings, one for all clips that show it
//! (`bsp_store::library::films::shelf`).
//!
//! - **A new one** the user picks on the page is kept there and then lies in the look that asked ([`follow`]).
//! - **One that no look names any more** goes once nothing brings it back ([`tidy_pictures`]): the page's Undo and
//!   a clip's are gone with the page and the clip.

use bsp_model::clip::overlay::films::{FilmId, Films};
use bsp_model::game::GameId;
use bsp_store::library::films::shelf::Shelf;
use egui::{Context, Vec2, vec2};
use ui_overlay::Target as _;
use ui_overlay::adding::Keep;

use super::Scope;
use crate::page::SettingsPage;

/// The proportions of the clips a picture is fitted into, for a look has none of its own.
const SCREEN: Vec2 = vec2(16.0, 9.0);

/// Goes on with the pictures: those of the look shown, and a new one the user picked.
pub(super) fn follow(page: &mut SettingsPage, ctx: &Context) {
    let shelf = Shelf::of(&page.paths);
    let board = &mut page.view.overlay;
    let spawner = &page.spawner;
    let id = || FilmId::new(&*page.clock);
    let keep = |_: &Option<GameId>| -> Keep {
        let shelf = shelf.clone();
        Box::new(move |id, png| shelf.put(id, png))
    };
    if let Some(laid) = board.adding.follow(id, keep, |job| spawner.spawn_kept(job)) {
        let game = laid.look.clone();
        let mut scope = Scope { overlay: &mut page.draft.overlay, game: game.as_ref() };
        if let Some(part) = laid.lay(&mut scope, SCREEN) {
            board.edit.select(part);
        }
    }
    let scope = Scope { overlay: &mut page.draft.overlay, game: board.game.as_ref() };
    let films = &scope.overlay().films;
    board.stills.follow(ctx, films, |id| vec![shelf.path(id)], |job| spawner.spawn(job));
}

/// Deletes the files no look names any more, unless `page`'s overlay page or a clip is open, whose Undo may still
/// bring one back (module doc). The shell calls it every frame.
pub fn tidy_pictures(page: &mut SettingsPage, is_clip_open: bool) {
    let looks = &page.draft.overlay;
    let films = || looks.games.values().chain([&looks.defaults]).map(|look| &look.films);
    page.pictures.see(films().flat_map(Films::ids));
    if is_clip_open || page.view.overlay.is_open() {
        return;
    }
    let gone = page.pictures.gone(films());
    if !gone.is_empty() {
        let shelf = Shelf::of(&page.paths);
        page.spawner.spawn_kept(move || shelf.remove(gone));
    }
}
