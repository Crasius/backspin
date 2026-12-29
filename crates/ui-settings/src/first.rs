//! What a first start asks of the settings, one thing at a time: the settings pages' own rows, so a
//! change saves, warns and reads as it does there. The app frames them (its first start) and says
//! what each is for, so the cards here have no title.
//!
//! Based on Nolardz' work in GitHub pull request 8.

use bsp_i18n::{LANGUAGES, language, t, text};
use bsp_model::settings::{HotkeyAction, LanguageChoice};
use egui::Ui;
use ui_theme::theme::tokens;
use ui_widgets::controls::dropdown::{self, Look};

use crate::page::{SettingsPage, quick};
use crate::ui::bind;
use crate::ui::table::{RowDef, RowId, Words};

/// One thing the first start asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// The key that saves a clip, and how long the clip is.
    Key,
    Microphone,
    /// Where the clips go.
    Folder,
}

impl Step {
    pub const ALL: [Self; 3] = [Self::Key, Self::Microphone, Self::Folder];
}

const fn row(id: RowId, label: bsp_i18n::Text) -> RowDef {
    RowDef { id, label: Words::Fixed(label), hint: None, also: None }
}

const KEY: &[RowDef] = &[
    row(RowId::Key(HotkeyAction::SaveClip), text!("action.save_clip")),
    row(RowId::ClipLength, text!("row.clip_length")),
];
const MICROPHONE: &[RowDef] = &[
    row(RowId::Microphone, text!("row.microphone")),
    row(RowId::MicrophoneDevice, text!("row.microphone_device")),
];
const FOLDER: &[RowDef] = &[RowDef {
    id: RowId::Folder,
    label: Words::Of(|page| page.texts.folder.clone()),
    hint: Some(Words::Of(|page| page.free.words(page.paths.clips_dir()))),
    also: None,
}];

/// Draws the rows of `step` in a card at `ui`'s cursor.
pub fn show(ui: &mut Ui, page: &mut SettingsPage, step: Step, now: f64) {
    bind::take_picked(page, now);
    if step == Step::Folder {
        page.free.want(ui.ctx(), page.paths.clips_dir(), now);
    }
    let rows = match step {
        Step::Key => KEY,
        Step::Microphone => MICROPHONE,
        Step::Folder => FOLDER,
    };
    bind::rows(ui, page, rows, now);
}

/// The app's languages as a small list, each by its own name.
pub fn languages(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    let names: Vec<&str> = LANGUAGES.iter().map(|language| language.name).collect();
    let mut at = LANGUAGES.iter().position(|own| own.tag == language().tag).unwrap_or(0);
    let look = Look::Panel(tokens::PANEL_DROPDOWN_WIDTH);
    if dropdown::choose(ui, look, &names, &mut at, t!("row.language"))
        && let Some(picked) = LANGUAGES.get(at)
    {
        quick::set_language(page, LanguageChoice::Of(picked), now);
    }
}
