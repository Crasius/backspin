//! An add-on's settings as the app draws them: the settings pages' own rows, from the
//! [`Setting`]s its package names and the values the host has.
//!
//! - A change is saved at once, as everywhere in the settings; a text when the field is left or
//!   Enter is pressed, so no half word is ever a value.
//! - A row that another switch governs ([`Setting::needs`]) stays where it is and rests while that
//!   switch is off.
//! - **A secret** is only ever sent, never read back: a set one shows as "Saved" with Remove. What
//!   is typed is forgotten the moment it is sent.
//!
//! What a user is typing is in [`Drafts`]; it goes with the field's focus.

use std::collections::HashMap;

use backspin_contract::decode;
use backspin_contract::link::AddonState;
use backspin_contract::package::{Setting, SettingKind, SettingValue, SettingValues};
use bsp_i18n::t;
use egui::Ui;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::dropdown::{self, Look};
use ui_widgets::controls::keys::{self, Capture};
use ui_widgets::controls::number::{Number, number};
use ui_widgets::controls::{field, toggles};
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};

use super::key_text;

/// The texts being typed, by add-on and setting.
#[derive(Default)]
pub struct Drafts(HashMap<(String, String), String>);

/// What the user changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    /// The add-on's settings, all of them; with the game they are for.
    Values(String, Option<String>, SettingValues),
    /// A secret by its name; an empty one removes it.
    Secret(String, String, String),
    /// Pick a folder for this setting.
    Folder(String, String),
}

/// The values of `addon` as they stand: what the user chose, else what it shipped with.
pub fn standing(addon: &AddonState) -> SettingValues {
    let mut values: SettingValues = decode(&addon.settings.0).unwrap_or_default();
    for setting in &addon.package.setup.settings {
        if !matches!(setting.kind, SettingKind::Secret { .. }) {
            values.entry(setting.key.clone()).or_insert_with(|| setting.default.clone());
        }
    }
    values
}

/// Whether the setting `setting` matters with these values.
fn matters(setting: &Setting, values: &SettingValues) -> bool {
    let governs = setting.needs.as_ref().and_then(|key| values.get(key));
    governs != Some(&SettingValue::Switch(false))
}

/// Draws the settings of `addon` in one card per heading, the ones without a heading first.
pub fn show(ui: &mut Ui, drafts: &mut Drafts, addon: &AddonState) -> Option<Changed> {
    let settings = &addon.package.setup.settings;
    let mut groups: Vec<&str> = Vec::new();
    for setting in settings {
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
            for setting in settings.iter().filter(|setting| setting.group == group) {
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
    let values = standing(addon);
    let is_set = addon.secrets.contains(&setting.key);
    let words =
        (setting.label.as_str(), (!setting.hint.is_empty()).then_some(setting.hint.as_str()));
    let room = control_size(&setting.kind, ui.available_width());
    let height = panel::setting_height(ui, ui.available_width(), words, room);
    // Two settings under different headings may have the same name.
    let row = |ui: &mut Ui| {
        rows.setting_of(ui, height, words, |ui| {
            if !matters(setting, &values) {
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
            let mut values = values;
            values.insert(setting.key.clone(), value);
            Some(Changed::Values(id.clone(), None, values))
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
        SettingKind::Switch => {
            let mut is_on = value == Some(&SettingValue::Switch(true));
            let changed = toggles::switch(ui, &mut is_on, label).changed();
            changed.then_some(SettingValue::Switch(is_on))
        }
        SettingKind::Number { min, max, step, unit } => {
            let current =
                if let Some(SettingValue::Number(number)) = value { *number } else { *min };
            if !unit.is_empty() {
                let ink = theme::palette(ui.ctx()).text_secondary;
                let words = egui::RichText::new(unit).font(TypeRole::Small.font()).color(ink);
                ui.label(words);
            }
            let signs = (t!("addon.less", name = label), t!("addon.more", name = label));
            let shown = Number {
                value: current,
                range: (*min, *max),
                step: *step,
                decimals: decimals(*step),
                name: label,
                signs: (&signs.0, &signs.1),
            };
            number(ui, &shown, tokens::ROW_STEPPER_WIDTH).map(SettingValue::Number)
        }
        SettingKind::Choice { choices } => {
            let labels: Vec<&str> = choices.iter().map(|choice| choice.label.as_str()).collect();
            let mut at = choices.iter().position(|choice| choice.value == said).unwrap_or(0);
            let look = Look::Panel(tokens::PANEL_DROPDOWN_WIDTH);
            let changed = dropdown::choose(ui, look, &labels, &mut at, label);
            changed.then(|| {
                SettingValue::Text(choices.get(at).map(|own| own.value.clone()).unwrap_or_default())
            })
        }
        SettingKind::Text { placeholder } => {
            typed(ui, drafts, (addon, setting), (placeholder, said)).map(SettingValue::Text)
        }
        SettingKind::Folder => {
            let ink = theme::palette(ui.ctx()).text_secondary;
            let room = tokens::ROW_FIELD_WIDTH.min(ui.available_width() - tokens::ROW_LABEL_KEEP);
            let shown = if said.is_empty() { t!("addon.no_folder") } else { said };
            let words = ui_theme::text::line(ui, shown, TypeRole::Small.font(), ink, room.max(0.0));
            ui.label(words);
            None
        }
        SettingKind::Key => {
            let bound = key_text::hotkey(said);
            match keys::key_capture(ui, bound, label).1 {
                Capture::Unchanged => None,
                Capture::Changed(key) => {
                    let key = key.and_then(key_text::written).unwrap_or_default();
                    Some(SettingValue::Text(key))
                }
            }
        }
        SettingKind::Secret { .. } => None,
    }
}

/// The decimals a step needs to be seen.
fn decimals(step: f64) -> u8 {
    if step.fract() == 0.0 {
        0
    } else if (step * 10.0).fract().abs() < 1e-9 {
        1
    } else {
        2
    }
}

/// A text field that keeps what is typed until it is left; the finished text when it changed.
fn typed(
    ui: &mut Ui,
    drafts: &mut Drafts,
    (addon, setting): (&str, &Setting),
    (placeholder, said): (&str, &str),
) -> Option<String> {
    let key = (addon.to_owned(), setting.key.clone());
    let mut text = drafts.0.remove(&key).unwrap_or_else(|| said.to_owned());
    let response = field::row_text_field(ui, &mut text, (placeholder, &setting.label));
    if response.has_focus() {
        drafts.0.insert(key, text);
        return None;
    }
    (response.lost_focus() && text != said).then_some(text)
}

/// A secret's field, or "Saved" with Remove; what to send for it.
fn secret(
    ui: &mut Ui,
    drafts: &mut Drafts,
    (addon, setting): (&str, &Setting),
    (placeholder, is_set): (&str, bool),
) -> Option<String> {
    let key = (addon.to_owned(), setting.key.clone());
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
    let mut text = drafts.0.remove(&key).unwrap_or_default();
    let response = field::row_secret_field(ui, &mut text, (placeholder, &setting.label));
    if response.has_focus() {
        drafts.0.insert(key, text);
        return None;
    }
    (response.lost_focus() && !text.trim().is_empty()).then(|| text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::{Package, Setup};
    use backspin_contract::{Blob, encode};

    use super::*;

    fn addon(settings: Vec<Setting>, own: &SettingValues) -> AddonState {
        let setup = Setup { settings, ..Setup::default() };
        let package = Package { id: "highlights".to_owned(), setup, ..Package::default() };
        AddonState { package, settings: Blob(encode(own)), ..AddonState::default() }
    }

    #[test]
    fn a_value_the_user_never_chose_is_the_shipped_one_and_a_secret_is_none() {
        let longest = Setting {
            key: "longest".to_owned(),
            kind: SettingKind::Number { min: 15.0, max: 300.0, step: 5.0, unit: "s".to_owned() },
            default: SettingValue::Number(60.0),
            needs: Some("by_itself".to_owned()),
            ..Setting::default()
        };
        let by_itself = Setting {
            key: "by_itself".to_owned(),
            default: SettingValue::Switch(true),
            ..Setting::default()
        };
        let webhook = Setting {
            key: "webhook".to_owned(),
            kind: SettingKind::Secret { placeholder: String::new() },
            ..Setting::default()
        };
        let own = SettingValues::from([("by_itself".to_owned(), SettingValue::Switch(false))]);
        let settings = vec![longest.clone(), by_itself, webhook];
        let values = standing(&addon(settings, &own));
        assert_eq!(values.get("longest"), Some(&SettingValue::Number(60.0)));
        assert_eq!(values.get("by_itself"), Some(&SettingValue::Switch(false)));
        assert_eq!(values.get("webhook"), None, "a secret never stands among the values");
        assert!(!matters(&longest, &values), "its switch is off");
    }
}
