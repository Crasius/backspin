//! Where clips go (`super`, module doc): the folder, how Windows reaches it, a user name and
//! password when the user gives one, and "Save and test" with the outcome under it.
//!
//! The form keeps what the user types until the settings change under it ([`Model`]'s
//! revision). The password field starts empty every time and says whether a login is stored; a
//! save sends a login only when the user typed a password, and keeps the stored one otherwise.

use bsp_cloud::target::share::{ShareLogin, ShareTarget};
use bsp_i18n::t;
use egui::Ui;
use ui_theme::theme::icons;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::field::{row_secret_field, row_text_field};
use ui_widgets::layout::panel::{card, group_title, message};

use super::{Ask, Model, Test, words};
use crate::settings::{Access, SharePlace};

/// The access modes in the order the dropdown lists them.
const ACCESS: [Access; 2] = [Access::Windows, Access::Saved];

/// An access mode in the user's words.
fn access_label(access: Access) -> &'static str {
    match access {
        Access::Windows => t!("place.windows"),
        Access::Saved => t!("place.login"),
    }
}

/// What the user types (module doc).
#[derive(Default)]
pub(crate) struct Form {
    revision: Option<u64>,
    pub(super) folder: String,
    pub(super) access: Access,
    pub(super) user: String,
    pub(super) password: String,
}

impl Form {
    /// Reads the model's place when the settings changed since the last read.
    pub(super) fn follow(&mut self, model: &Model) {
        if self.revision == Some(model.revision) {
            return;
        }
        let place = model.place();
        *self = Self {
            revision: Some(model.revision),
            folder: place.map(|place| place.folder.clone()).unwrap_or_default(),
            access: place.map(|place| place.access).unwrap_or_default(),
            user: model.stored_user.clone().unwrap_or_default(),
            password: String::new(),
        };
    }

    /// The place as the form has it, with the saved one's rule and check.
    fn place(&self, model: &Model) -> SharePlace {
        let saved = model.place();
        SharePlace {
            folder: self.folder.trim().to_owned(),
            access: self.access,
            after_upload: saved.map(|place| place.after_upload).unwrap_or_default(),
            last_check: saved.and_then(|place| place.last_check),
        }
    }

    /// The form holds what is saved: a test of the saved place answers it.
    fn is_saved(&self, model: &Model) -> bool {
        let same_user = self.access == Access::Windows
            || model.stored_user.as_deref() == Some(self.user.trim());
        model.place().is_some_and(|saved| saved.same_place(&self.place(model)))
            && same_user
            && self.password.is_empty()
    }

    /// Why the form cannot be saved yet, in words; `None` when it can.
    fn missing(&self, model: &Model) -> Option<&'static str> {
        let user_kept = model.stored_user.as_deref() == Some(self.user.trim());
        if self.folder.trim().is_empty() {
            Some(t!("missing.folder"))
        } else if ShareTarget::new(&self.folder, None).is_err() {
            Some(t!("missing.no_path"))
        } else if self.access == Access::Saved && self.user.trim().is_empty() {
            Some(t!("missing.user"))
        } else if self.access == Access::Saved && self.password.is_empty() && !user_kept {
            Some(t!("missing.password"))
        } else {
            None
        }
    }

    /// Draws the group (module doc).
    pub(super) fn show(&mut self, ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
        group_title(ui, t!("place.title"));
        card(ui, None, |ui, rows| {
            let note = Some(t!("place.folder_note"));
            rows.setting(ui, (t!("place.folder"), note), |ui| {
                row_text_field(ui, &mut self.folder, (r"\\nas\clips", t!("place.folder")))
            });
            rows.setting(ui, (t!("place.sign_in"), None), |ui| {
                let labels = ACCESS.map(access_label);
                let mut picked =
                    ACCESS.iter().position(|access| *access == self.access).unwrap_or(0);
                if dropdown::choose(ui, Look::PANEL, &labels, &mut picked, t!("place.sign_in"))
                    && let Some(access) = ACCESS.get(picked)
                {
                    self.access = *access;
                }
            });
            if self.access == Access::Saved {
                rows.setting(ui, (t!("place.user"), None), |ui| {
                    row_text_field(ui, &mut self.user, (r"nas\clips", t!("place.user")))
                });
                let stored = match &model.stored_user {
                    Some(_) => t!("place.password_stored"),
                    None => t!("place.password_kept"),
                };
                rows.setting(ui, (t!("place.password"), Some(stored)), |ui| {
                    row_secret_field(ui, &mut self.password, ("", t!("place.password")))
                });
            }
            let missing = self.missing(model);
            let testing = model.test == Some(Test::Testing);
            rows.setting(ui, (t!("place.connection"), missing), |ui| {
                let saved = self.is_saved(model);
                let (label, icon) = if saved {
                    (t!("test.again"), icons::ARROW_CLOCKWISE)
                } else {
                    (t!("test.save"), icons::LINK_SIMPLE)
                };
                let button = Button::primary(label).with_icon(icon).busy(testing);
                let enabled = missing.is_none() && !testing;
                if ui.add_enabled_ui(enabled, |ui| button.show(ui)).inner.clicked() {
                    asks.push(if saved { Ask::Test } else { self.save(model) });
                }
            });
            if let Some((line, tone)) = words::test(model) {
                message(ui, &line, tone, None);
            } else if model.place().is_none() {
                message(ui, t!("test.first"), Tone::Neutral, None);
            }
        });
    }

    /// The save of the form; a typed password leaves the form with it.
    fn save(&mut self, model: &Model) -> Ask {
        let password = std::mem::take(&mut self.password);
        let login = (self.access == Access::Saved && !password.is_empty())
            .then(|| ShareLogin::new(&self.user, password))
            .flatten();
        let mut place = self.place(model);
        if model.place().is_none_or(|saved| !saved.same_place(&place)) {
            place.last_check = None;
        }
        Ask::Save { place: Box::new(place), login }
    }
}
