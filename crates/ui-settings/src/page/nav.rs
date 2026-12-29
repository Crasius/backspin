//! Where the shell moves the page (`SettingsPage::arrive`, `open` and `back`): arriving at a page
//! from the sidebar or the history, opening a section from another page, and the user's Back over a
//! page that is no history entry (a game's page).

use super::{Page, Section, SettingsPage};
use crate::ui::about::activity::Dialog;
use crate::ui::table;

pub(super) fn arrive(settings: &mut SettingsPage, page: Page) {
    if page == Page::Games {
        settings.view.game = None;
    }
    settings.live.rebase(&settings.draft);
}

/// A game's page leaves for the gallery, as its way back does; only while no search hides it.
pub(super) fn back(settings: &mut SettingsPage, page: Page, query: &str) -> bool {
    let is_game_shown = page == Page::Games && table::normalized(query).is_none();
    is_game_shown && settings.view.game.take().is_some()
}

pub(super) fn open(settings: &mut SettingsPage, section: Section) -> Page {
    settings.view.target = Some(section);
    match section {
        Section::Games => settings.view.game = None,
        Section::Activity => settings.view.activity = Dialog::Opening,
        _ => {}
    }
    section.page()
}
