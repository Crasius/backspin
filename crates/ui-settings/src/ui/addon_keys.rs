//! The add-ons' keys at the end of the page Keys: what each one does and whose it is, with a key cap
//! as Backspin's own actions have. Under a row that has not the key it would stands who uses it.
//!
//! This crate knows no add-on: the shell gives the rows and decides ([`crate::AddonKey`]).

use bsp_i18n::t;
use egui::Ui;
use ui_theme::theme::tokens;
use ui_widgets::controls::chips;
use ui_widgets::controls::keys::{self, Capture};

use super::card::{self, Words};
use super::{CARD_MIN, LINE_GAP, columns};
use crate::page::SettingsPage;

/// Draws them, or nothing without any.
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage) {
    if page.addon_keys.all.is_empty() {
        return;
    }
    ui.add_space(LINE_GAP);
    let none = None::<fn(&mut Ui, &mut SettingsPage)>;
    columns(ui, page, CARD_MIN, group, none);
}

fn group(ui: &mut Ui, page: &mut SettingsPage) {
    let (title, head) = (t!("group.addon_keys"), t!("group.addon_keys_head"));
    let keys = &mut page.addon_keys;
    card::group(ui, title, Some(head), |ui, card| {
        for own in &keys.all {
            let words = Words::new(&own.label, Some(&own.addon));
            // Two add-ons may call what they do the same.
            let capture = ui.push_id(&own.id, |ui| {
                card.row(ui, words, tokens::SETTINGS_ROW, |ui, label| {
                    let (cap, answer) = keys::key_capture(ui, own.key, &own.label);
                    cap.labelled_by(label);
                    answer
                })
            });
            if let Capture::Changed(key) = capture.inner {
                keys.asked = Some((own.id.clone(), key));
            }
            if let Some(note) = &own.note {
                card.line(ui, note, chips::Tone::Warning, None);
            }
        }
    });
}
