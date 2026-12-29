//! The page's part of the input rows: the keyboards with analog keys the recorder found, for the
//! line under "Record press depth", and the input overlay's defaults the editor's "Applies to"
//! changed.

use bsp_i18n::{Text, text};
use bsp_ipc::Command;
use bsp_model::control::{AnalogKeyboard, AnalogState};
use bsp_model::settings::OverlaySettings;

use super::{Page, SettingsPage};
use crate::logic::fields::Field;
use crate::save::When;

/// The line under "Record press depth" until the recorder told what it found.
pub(crate) const NOT_TOLD: Text = text!("keyboards.not_told");

/// What the recorder told of the keyboards with analog keys.
#[derive(Default)]
pub(crate) struct Keyboards {
    /// `None` until the recorder answered.
    found: Option<Vec<AnalogKeyboard>>,
    /// The page asked the recorder that runs now.
    is_asked: bool,
}

impl Keyboards {
    /// The recorder's list: its answer, or its news of a change.
    pub(super) fn set(&mut self, found: &[AnalogKeyboard]) {
        self.found = Some(found.to_vec());
    }

    /// The recorder came back: the next page with the row asks it again.
    pub(super) fn ask_again(&mut self) {
        self.is_asked = false;
    }

    /// The line under "Record press depth": what the recorder does with the keyboard it reads,
    /// then with each one it does not read.
    pub(crate) fn line(&self) -> String {
        let Some(found) = &self.found else {
            return NOT_TOLD.get().to_owned();
        };
        if found.is_empty() {
            return format!("{}.", AnalogKeyboard::NONE_FOUND.get());
        }
        let is_read = |keyboard: &&AnalogKeyboard| keyboard.state != AnalogState::NotRead;
        let read = found.iter().filter(is_read);
        let others = found.iter().filter(|keyboard| !is_read(keyboard));
        let lines: Vec<String> = read.chain(others).map(AnalogKeyboard::line).collect();
        format!("{}.", lines.join(". "))
    }
}

/// Asks the recorder for its keyboards with analog keys when a page with the press depth row
/// shows, once per recorder: it tells every later change by itself.
pub(super) fn ask_keyboards(settings: &mut SettingsPage, page: Page) {
    if matches!(page, Page::Recording | Page::Games) && !settings.keyboards.is_asked {
        settings.keyboards.is_asked = true;
        settings.wire.outbox.push(Command::ListAnalogKeyboards);
    }
}

/// The editor's "Applies to" changed the input overlay of a game or of all games: the settings
/// hold it from now on and are saved.
pub(super) fn set_overlay(settings: &mut SettingsPage, overlay: OverlaySettings, now: f64) {
    if settings.draft.overlay != overlay {
        settings.draft.overlay = overlay;
        settings.commit(Field::Overlay, When::Now, now);
    }
}

/// As [`set_overlay`], for the switches of the layers over the clips.
pub(super) fn set_layers(
    settings: &mut SettingsPage,
    layers: bsp_model::settings::LayerSettings,
    now: f64,
) {
    if settings.draft.layers != layers {
        settings.draft.layers = layers;
        settings.commit(Field::Overlay, When::Now, now);
    }
}
