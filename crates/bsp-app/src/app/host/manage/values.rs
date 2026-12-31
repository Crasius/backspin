//! An add-on's settings as the app draws them: the settings pages' own rows, from the
//! [`Setting`]s its package names and the values the host has.
//!
//! - The controls are `ui_view::form`'s, which the player shares.
//! - A row that another switch governs ([`Setting::needs`]) stays where it is and rests while that
//!   switch is off.
//! - **For one game** ([`show_for`]): the settings a game can have too ([`Setting::is_per_game`]),
//!   with the value that holds there. One the user set for it wears the accent dot and has Reset
//!   beside it, as Recording's and Audio's rows on the game's page; one that rests is left out, as
//!   beside the clip in the player.
//! - **A secret** is only ever sent, never read back: a set one shows as "Saved" with Remove. What
//!   is typed is forgotten the moment it is sent.

use backspin_contract::decode;
use backspin_contract::link::AddonState;
use backspin_contract::package::{Setting, SettingKind, SettingValue, SettingValues};
use backspin_contract::place::Place;
use bsp_i18n::t;
use egui::Ui;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_view::form::{self, Drafts};
use ui_widgets::controls::buttons::{Button, width_of};
use ui_widgets::controls::field;
use ui_widgets::controls::keys::{self, Capture};
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{self, Rows, card};

use crate::app::host::keys::text;

/// What the user changed.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    /// One of the add-on's settings, for a game or for all; none is Reset.
    Value(Whose, Option<SettingValue>),
    /// A secret by its name; an empty one removes it.
    Secret(String, String, String),
    /// Pick a folder for this setting.
    Folder(Whose),
}

/// A setting of an add-on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Whose {
    pub addon: String,
    pub key: String,
    /// The game it is set for; without one it is for all.
    pub game: Option<String>,
}

/// Draws the settings of `addon` in one card per heading, the ones without a heading first.
pub fn show(ui: &mut Ui, drafts: &mut Drafts, addon: &AddonState) -> Option<Changed> {
    cards(ui, drafts, addon, None)
}

/// Draws those of `addon` a game can have too, for `game` (module doc), under the add-on's name.
pub fn show_for(
    ui: &mut Ui,
    drafts: &mut Drafts,
    addon: &AddonState,
    game: &str,
) -> Option<Changed> {
    cards(ui, drafts, addon, Some(game))
}

/// Whether `addon` has settings that stand on a page of the app's: it is on, brings no page for
/// them itself, and they are neither a game's, which stand on the game's page, nor a layer's, which
/// stand where layers are edited.
pub fn has_form(addon: &AddonState) -> bool {
    let setup = &addon.package.setup;
    let has = |place: &Place| setup.contributions.iter().any(|own| own.place == *place);
    addon.is_on
        && setup.games.is_empty()
        && !has(&Place::Settings)
        && !has(&Place::Overlay)
        && setup.settings.iter().any(|own| !own.is_hidden)
}

/// Whether a game can have settings of its own of `addon`.
pub fn has_per_game(addon: &AddonState) -> bool {
    let setup = &addon.package.setup;
    let is_layer = setup.contributions.iter().any(|own| own.place == Place::Overlay);
    !is_layer && setup.settings.iter().any(|own| own.is_per_game && !own.is_hidden)
}

fn cards(
    ui: &mut Ui,
    drafts: &mut Drafts,
    addon: &AddonState,
    game: Option<&str>,
) -> Option<Changed> {
    let values = form::standing(addon, game, None);
    let is_shown = |own: &&Setting| {
        !own.is_hidden && (game.is_none() || (own.is_per_game && form::matters(own, &values)))
    };
    let settings = || addon.package.setup.settings.iter().filter(is_shown);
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
        let name = &addon.package.name;
        let title = match (game, group) {
            (None, "") => t!("addon.settings").to_owned(),
            (None, group) => group.to_owned(),
            (Some(_), "") => name.clone(),
            (Some(_), group) => format!("{name}, {group}"),
        };
        panel::group_title(ui, &title);
        card(ui, None, |ui, rows| {
            for setting in settings().filter(|setting| setting.group == group) {
                changed =
                    row(ui, rows, drafts, (addon, game), (setting, &values)).or(changed.take());
            }
        });
    }
    changed
}

/// Whether the user gave `game` a value of its own for `setting`.
fn is_own(addon: &AddonState, game: Option<&str>, setting: &Setting) -> bool {
    let of_game = game.and_then(|game| addon.games.get(game));
    let of_game = of_game.and_then(|own| decode::<SettingValues>(&own.0).ok());
    of_game.is_some_and(|own| own.contains_key(&setting.key))
}

fn row(
    ui: &mut Ui,
    rows: &mut Rows,
    drafts: &mut Drafts,
    (addon, game): (&AddonState, Option<&str>),
    (setting, values): (&Setting, &SettingValues),
) -> Option<Changed> {
    let id = &addon.package.id;
    let whose =
        || Whose { addon: id.clone(), key: setting.key.clone(), game: game.map(str::to_owned) };
    let owner = game.map_or_else(|| id.clone(), |game| format!("{id} {game}"));
    let is_own = is_own(addon, game, setting);
    let is_set = addon.secrets.contains(&setting.key);
    let words =
        (setting.label.as_str(), (!setting.hint.is_empty()).then_some(setting.hint.as_str()));
    let mut room = control_size(&setting.kind, ui.available_width() - 2.0 * panel::ROW_PAD_X);
    if is_own {
        room.x += width_of(ui, t!("addon.reset"), false) + tokens::SPACE_M;
    }
    let height = panel::setting_height(ui, ui.available_width(), words, room);
    // Two settings under different headings may have the same name.
    let row = |ui: &mut Ui| {
        rows.setting_of(ui, (height, is_own), words, |ui| {
            if !form::matters(setting, values) {
                ui.disable();
            }
            if let SettingKind::Secret { placeholder } = &setting.kind {
                let typed = secret(ui, drafts, (id, setting), (placeholder, is_set))?;
                return Some(Changed::Secret(id.clone(), setting.key.clone(), typed));
            }
            let picks = setting.kind == SettingKind::Folder
                && Button::secondary(t!("addon.change")).named(&setting.label).show(ui).clicked();
            let value = control(ui, drafts, (&owner, setting), values.get(&setting.key));
            // Left of the control, which keeps its place.
            let name = t!("addon.reset_of", name = &setting.label);
            if is_own && Button::subtle(t!("addon.reset")).named(&name).show(ui).clicked() {
                return Some(Changed::Value(whose(), None));
            }
            if picks {
                return Some(Changed::Folder(whose()));
            }
            value.map(|value| Changed::Value(whose(), Some(value)))
        })
    };
    ui.push_id(&setting.key, row).inner
}

/// The most room the control of a kind takes in a row with `row` between its paddings.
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
