//! What a change of the user's does to the page. One that restarts the recorder waits
//! (`logic::live`): Apply saves it, Undo shows the saved values again.

use bsp_model::settings::GameField;

use super::SettingsPage;
use crate::logic::fields::Field;
use crate::logic::games::is_offered;
use crate::save::When;
use crate::texts::{Inputs, Texts};

/// Takes the change of `field` into the draft; whether there is something new to save.
pub(super) fn take(page: &mut SettingsPage, field: Field) -> bool {
    let game = page.scope().cloned();
    if let (Some(game), Some(sheet)) = (&game, &page.sheet) {
        // Each field the row's control changed in the sheet becomes the game's own value.
        let before = page.draft.for_game(game);
        for &own in GameField::ALL {
            if is_offered(own) && own.differs(&before, &sheet.settings) {
                page.draft.per_game.set(game, own, &sheet.settings);
            }
        }
    }
    page.draft = std::mem::take(&mut page.draft).normalized();
    page.revision += 1;
    page.last_field = Some(field);
    page.last_game = game;
    page.messages.changed(field);
    if field == Field::ClipsFolder {
        page.paths = page.paths.clone().with_storage(&page.draft.storage);
    }
    let is_new = page.live.changed(&page.draft);
    page.refresh();
    is_new
}

/// Every text, message and list that follows from the draft.
pub(super) fn follow(page: &mut SettingsPage) {
    let inputs = Inputs {
        settings: &page.draft,
        devices: page.devices.as_deref(),
        gpus: page.gpus.as_deref(),
        screen: page.screen,
        integrations: page.integrations.as_deref(),
        paths: &page.paths,
        running: page.live.running(),
        detected: &page.detected_games,
    };
    page.texts = Texts::build(&inputs);
    page.messages.derive(&page.draft, page.devices.as_deref(), page.gpus.as_deref());
    // The open game page's sheet follows the draft; a page that closed lets it go.
    page.sheet = page.view.game.as_ref().map(|game| page.sheet_of(game));
}

pub(super) fn apply(page: &mut SettingsPage, now: f64) {
    page.live.apply(&page.draft);
    page.saver.schedule(When::Now, now);
    page.refresh();
}

pub(super) fn undo(page: &mut SettingsPage) {
    page.draft = page.live.undone();
    page.revision += 1;
    page.live.changed(&page.draft);
    page.refresh();
}
