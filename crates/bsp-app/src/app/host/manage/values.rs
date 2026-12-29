//! An add-on's settings as the app draws them: the settings pages' own rows, from the
//! [`Setting`]s its package names and the values the host has.
//!
//! - The controls are `ui_view::form`'s, which the player shares.
//! - A row that another switch governs ([`Setting::needs`]) stays where it is and rests while that
//!   switch is off.
//! - **A secret** is only ever sent, never read back: a set one shows as "Saved" with Remove. What
//!   is typed is forgotten the moment it is sent.

use backspin_contract::link::AddonState;
use backspin_contract::package::{Setting, SettingKind, SettingValue};
use bsp_i18n::t;
use egui::Ui;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::form::{self, Drafts};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field;
use ui_widgets::controls::keys::{self, Capture};
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};

use crate::app::host::keys::text;

/// What the user changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    /// One of the add-on's settings, for all clips.
    Value(String, String, SettingValue),
    /// A secret by its name; an empty one removes it.
    Secret(String, String, String),
    /// Pick a folder for this setting.
    Folder(String, String),
}

/// Draws the settings of `addon` in one card per heading, the ones without a heading first.
pub fn show(ui: &mut Ui, drafts: &mut Drafts, addon: &AddonState) -> Option<Changed> {
    let settings = || addon.package.setup.settings.iter().filter(|own| !own.is_hidden);
    let mut groups: Vec<&str> = Vec::new();
    for setting in settings() {
        if !groups.contains(&setting.group.as_str()) {
            groups.push(&setting.group);
        }
    }
    groups.sort_by_key(|group| !group.is_empty());
    let mut changed = None;
    for (index, group) in groups.into_iter().enumerate() {
        if index > 0 {
            ui.add_space(frame::LINE_GAP);
        }
        panel::group_title(ui, if group.is_empty() { t!("addon.settings") } else { group });
        card(ui, None, |ui, rows| {
            for setting in settings().filter(|setting| setting.group == group) {
                changed = row(ui, rows, drafts, addon, setting).or(changed.take());
            }
        });
    }
    changed
}

fn row(
    ui: &mut Ui,
    rows: &mut Rows,
    drafts: &mut Drafts,
    addon: &AddonState,
    setting: &Setting,
) -> Option<Changed> {
    let id = &addon.package.id;
    let values = form::standing(addon, None, None);
    let is_set = addon.secrets.contains(&setting.key);
    let words =
        (setting.label.as_str(), (!setting.hint.is_empty()).then_some(setting.hint.as_str()));
    let room = control_size(&setting.kind, ui.available_width());
    let height = panel::setting_height(ui, ui.available_width(), words, room);
    // Two settings under different headings may have the same name.
    let row = |ui: &mut Ui| {
        rows.setting_of(ui, height, words, |ui| {
            if !form::matters(setting, &values) {
                ui.disable();
            }
            if let SettingKind::Secret { placeholder } = &setting.kind {
                let typed = secret(ui, drafts, (id, setting), (placeholder, is_set))?;
                return Some(Changed::Secret(id.clone(), setting.key.clone(), typed));
            }
            if setting.kind == SettingKind::Folder
                && Button::secondary(t!("addon.change")).named(&setting.label).show(ui).clicked()
            {
                return Some(Changed::Folder(id.clone(), setting.key.clone()));
            }
            let value = control(ui, drafts, (id, setting), values.get(&setting.key))?;
            Some(Changed::Value(id.clone(), setting.key.clone(), value))
        })
    };
    ui.push_id(&setting.key, row).inner
}

/// The most room the control of a kind takes in a row `row` wide.
fn control_size(kind: &SettingKind, row: f32) -> egui::Vec2 {
    let width = match kind {
        SettingKind::Switch => tokens::ROW_CONTROL,
        SettingKind::Number { .. } | SettingKind::Choice { .. } => tokens::PANEL_DROPDOWN_WIDTH,
        _ => tokens::ROW_FIELD_WIDTH.min(row - tokens::ROW_LABEL_KEEP),
    };
    egui::vec2(width, tokens::ROW_CONTROL)
}

/// The control of `setting` showing `value`; the new value.
fn control(
    ui: &mut Ui,
    drafts: &mut Drafts,
    (addon, setting): (&str, &Setting),
    value: Option<&SettingValue>,
) -> Option<SettingValue> {
    let label = setting.label.as_str();
    let said = match value {
        Some(SettingValue::Text(text)) => text.as_str(),
        _ => "",
    };
    match &setting.kind {
        SettingKind::Folder => {
            let ink = theme::palette(ui.ctx()).text_secondary;
            let room = tokens::ROW_FIELD_WIDTH.min(ui.available_width() - tokens::ROW_LABEL_KEEP);
            let shown = if said.is_empty() { t!("addon.no_folder") } else { said };
            let words = ui_theme::text::line(ui, shown, TypeRole::Small.font(), ink, room.max(0.0));
            ui.label(words);
            None
        }
        SettingKind::Key => {
            let bound = text::hotkey(said);
            match keys::key_capture(ui, bound, label).1 {
                Capture::Unchanged => None,
                Capture::Changed(key) => {
                    let key = key.and_then(text::written).unwrap_or_default();
                    Some(SettingValue::Text(key))
                }
            }
        }
        SettingKind::Secret { .. } => None,
        _ => form::control(ui, drafts, (addon, setting), value, tokens::PANEL_DROPDOWN_WIDTH),
    }
}

/// A secret's field, or "Saved" with Remove; what to send for it.
fn secret(
    ui: &mut Ui,
    drafts: &mut Drafts,
    (addon, setting): (&str, &Setting),
    (placeholder, is_set): (&str, bool),
) -> Option<String> {
    if is_set {
        let remove = t!("addon.remove_secret", name = &setting.label);
        let removes = Button::secondary(t!("addon.remove")).named(&remove).show(ui).clicked();
        let palette = theme::palette(ui.ctx());
        ui.label(
            egui::RichText::new(t!("addon.saved"))
                .font(TypeRole::Body.font())
                .color(palette.text_secondary),
        );
        let (slot, _) =
            ui.allocate_exact_size(egui::Vec2::splat(tokens::ICON), egui::Sense::hover());
        let (at, ink) = (slot.center(), palette.success);
        ui_widgets::glyph::paint(ui, icons::CHECK_CIRCLE, at, tokens::ICON, ink);
        return removes.then(String::new);
    }
    let typed = drafts.typed((addon, &setting.key), "", |text| {
        field::row_secret_field(ui, text, (placeholder, &setting.label))
    });
    typed.map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
}
