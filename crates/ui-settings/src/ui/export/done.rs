//! "When an export is done" (`super` module doc): what the Exports folder holds with Empty in
//! the card's head, the folder with Change and Open, and the switch "Open the folder".
//!
//! - **Change** opens the shell's folder picker in the folder in use; a folder goes through
//!   `limits::parse_folder` (a full path outside `OneDrive`), the default one is stored as the
//!   default (`ExportSettings::folder` `None`, so it follows the clips folder), Cancel keeps the
//!   folder, and a picker that did not open says so under the row.
//! - **Open** makes the folder when no export made it yet and asks the shell to open it.
//! - **Empty** asks first, naming the count, the size and the folder and saying that they are
//!   deleted permanently, with Cancel focused; its files are deleted for good
//!   (`crate::export_folder`, module doc), outside the app's Undo, as a clip's delete asks too
//!   (rule `ui`). A file that stayed is named under the card with Open folder.

use std::path::PathBuf;

use bsp_i18n::{Text, kept, t, text};
use egui::{Id, Ui};
use ui_base::platform::PickedFolder;
use ui_theme::theme::tokens;
use ui_widgets::controls::chips::Tone;
use ui_widgets::layout::{dialog, panel};

use super::{head, message, title};
use crate::logic::export::{self as logic, emptied_words, size_words};
use crate::logic::fields::{Field, FieldMessage};
use crate::logic::limits;
use crate::page::{Action, SettingsPage};
use crate::save::When;
use crate::ui::bind::UNREADABLE;
use crate::ui::card::{self, Words};
use crate::ui::controls;

const EMPTY: Text = text!("export.empty");

/// The folder exports go to now.
pub(super) fn folder(page: &SettingsPage) -> PathBuf {
    page.draft.export.exports_folder(page.paths.clips_dir())
}

/// The card (module doc).
pub(super) fn show(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    title(ui, t!("group.export_done"));
    let folder = folder(page);
    let read = page.view.export.folder.of(&folder);
    let holds = read.found().is_some_and(|found| found.files > 0);
    card::card(ui, None, |ui, card| {
        let words = logic::folder_words(read);
        if head(ui, &words, (EMPTY.get(), t!("export.empty_name")), holds) {
            page.view.export.asking = Some(true);
        }
        let path = folder.display().to_string();
        let row =
            Words::new(t!("row.export_folder"), Some(&path)).about(t!("explain.export_folder"));
        let (change, open) = card.row(ui, row, tokens::SETTINGS_ROW, |ui, _| {
            // Right to left: Open at the end.
            let open = controls::button(ui, t!("button.open"), t!("export.open_folder"));
            let change = controls::button(ui, t!("button.change"), t!("export.change_folder"));
            (change, open)
        });
        if change && page.view.export.picking.is_none() {
            let start =
                if folder.is_dir() { folder.clone() } else { page.paths.clips_dir().to_path_buf() };
            page.view.export.picking = Some((page.pick_folder)(&start, ui.ctx()));
        }
        if open {
            match std::fs::create_dir_all(&folder) {
                Ok(()) => page.request(Action::OpenFolder(folder.clone())),
                Err(error) => {
                    let why = kept!("export.no_folder", error = error.to_string());
                    page.messages
                        .refuse(Field::ExportFolder, move || FieldMessage::error(why.said()));
                }
            }
        }
        message(ui, page, Field::ExportFolder, now);
        let words = Words::new(t!("row.export_reveal"), Some(t!("row.export_reveal_hint")))
            .about(t!("explain.export_reveal"));
        let mut reveal = page.draft.export.reveal;
        if card.row(ui, words, tokens::SETTINGS_ROW, |ui, label| {
            controls::switch(ui, &mut reveal, (t!("row.export_reveal"), label))
        }) {
            page.draft.export.reveal = reveal;
            page.commit(Field::ExportFolder, When::Now, now);
        }
        emptied(ui, page, &folder);
    });
}

/// The line under the card after an Empty that left files (module doc).
fn emptied(ui: &mut Ui, page: &mut SettingsPage, folder: &std::path::Path) {
    let Some(words) = page.view.export.folder.emptied(folder).and_then(emptied_words) else {
        return;
    };
    if panel::message(ui, &words, Tone::Warning, Some(t!("export.open_after"))) {
        page.view.export.folder.forget_emptied();
        page.request(Action::OpenFolder(folder.to_path_buf()));
    }
}

/// Empty's question while it stands (module doc).
pub(super) fn question(ui: &Ui, page: &mut SettingsPage, now: f64) {
    let Some(is_new) = page.view.export.asking else { return };
    let folder = folder(page);
    let Some(found) = page.view.export.folder.of(&folder).found() else {
        page.view.export.asking = None;
        return;
    };
    let line = t!(
        "export.empty_line",
        count = found.files,
        size = size_words(found.bytes),
        folder = folder.display().to_string()
    );
    let question = dialog::Question {
        id: Id::unique("ui-settings empty exports"),
        title: t!("export.empty_question"),
        lines: &[&line],
        yes: t!("export.empty_yes"),
        is_destructive: true,
        focus: dialog::Focus::No,
        is_new,
    };
    match dialog::ask(ui.ctx(), &question) {
        dialog::Answer::Yes => {
            page.view.export.asking = None;
            page.view.export.folder.empty(ui.ctx(), &folder, now);
        }
        dialog::Answer::No => page.view.export.asking = None,
        dialog::Answer::Open => page.view.export.asking = Some(false),
    }
}

/// Takes the folder picker's answer once it is there (module doc).
pub(super) fn take_picked(page: &mut SettingsPage, now: f64) {
    let Some(picking) = &page.view.export.picking else { return };
    let answer = match picking.try_recv() {
        Ok(answer) => answer,
        Err(std::sync::mpsc::TryRecvError::Empty) => return,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            PickedFolder::Failed(t!("picker.stopped").to_owned())
        }
    };
    page.view.export.picking = None;
    let field = Field::ExportFolder;
    let refused = match answer {
        PickedFolder::Cancelled => return,
        PickedFolder::Failed(why) => kept!("export.no_picker", why),
        PickedFolder::Chosen(chosen) => match chosen.to_str().map(limits::parse_folder) {
            Some(Ok(Some(picked))) => {
                let default = page.paths.clips_dir().join(bsp_model::settings::DEFAULT_FOLDER_NAME);
                page.draft.export.folder = (picked != default).then_some(picked);
                page.commit(field, When::Now, now);
                return;
            }
            Some(Ok(None)) => return,
            Some(Err(refusal)) => {
                return page.messages.refuse(field, move || FieldMessage::error(refusal.message()));
            }
            None => UNREADABLE.into(),
        },
    };
    page.messages.refuse(field, move || FieldMessage::error(refused.said()));
}
