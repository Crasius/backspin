//! A change that waits for a restart of the recorder (`logic::live`): Apply saves it, Undo
//! shows the saved values again.

use super::SettingsPage;
use crate::save::When;

pub(super) fn apply(settings: &mut SettingsPage, now: f64) {
    settings.live.apply(&settings.draft);
    settings.saver.schedule(When::Now, now);
    settings.refresh();
}

pub(super) fn undo(settings: &mut SettingsPage) {
    settings.draft = settings.live.undone();
    settings.revision += 1;
    settings.live.changed(&settings.draft);
    settings.refresh();
}
