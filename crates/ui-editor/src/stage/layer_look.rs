//! How a layer of an add-on looks, set beside the clip it stands on: the add-on's own settings in the
//! side panel, in place of the clip's details.
//!
//! ```text
//! [< Back]  Mouse trail
//! [ This clip              v ]             Reset
//! Look                             [ Plate    v ]
//! Your own look                          [switch]
//! ...
//! [ Key overlay ]
//! ```
//!
//! - **For whom** is the Overlay section's list (`super::choice`): this clip, its game or all games.
//!   The nearest value wins, so a value the user sets for the clip stays when the game's changes.
//!   "Reset" takes back what was set there.
//! - **What it shows** are the settings a game can have too ([`Setting::is_per_game`]); one a switch
//!   governs only while that switch is on. The pages the add-on has for its settings open from the
//!   foot.
//! - **Saving.** Each change goes to the host at once, which keeps the clip's in its sidecar as a
//!   fact of the add-on ([`CLIP_SETTINGS`]); until its file is read again the stage holds them
//!   ([`Looks`]). The layer is painted anew by itself.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use backspin_contract::clip::ClipId;
use backspin_contract::link::AddonState;
use backspin_contract::package::{CLIP_SETTINGS, Setting, SettingValue, SettingValues};
use backspin_contract::place::Place;
use backspin_contract::{decode, encode};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bsp_i18n::t;
use bsp_model::clip::Sidecar;
use bsp_model::clip::layers::Whose;
use bsp_model::clip::overlay::of_addon;
use egui::{Align, Id, Layout, Rect, Sense, Ui, Vec2, pos2, vec2};
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_view::form::{self, Drafts};
use ui_view::{Added, For};
use ui_widgets::controls::buttons::Button;

use super::Stage;
use super::act::Intent;
use super::choice;
use super::parts::{self, SIDE_PAD};
use super::viewer::{DETAIL_ROW, detail_scroll};

/// The most room of a list or a number, so its name keeps some.
const CONTROL: f32 = 150.0;
const GAP: f32 = tokens::GAP_10;

/// The layer whose look the panel shows, and the clip's own values.
#[derive(Default)]
pub(super) struct Looks {
    open: Option<Rc<Added>>,
    /// The page is new: it starts at its top.
    is_new: bool,
    drafts: Drafts,
    /// The clip's own values by add-on, once the user looked at them (module doc, Saving).
    own: HashMap<String, SettingValues>,
}

impl Looks {
    pub fn show(&mut self, added: &Rc<Added>) {
        (self.open, self.is_new) = (Some(Rc::clone(added)), true);
    }

    /// Back to the clip's details; whether a look was open.
    pub fn close(&mut self) -> bool {
        self.open.take().is_some()
    }

    /// The layer's name while its look is open and it still stands over the clip.
    pub fn title(&self, over: &[Rc<Added>]) -> Option<String> {
        let open = self.open.as_ref()?;
        over.contains(open).then(|| choice::title_of(open).to_owned())
    }
}

/// The clip's own values of `addon` in its sidecar.
fn in_file(sidecar: &Sidecar, addon: &str) -> SettingValues {
    let own = match sidecar.ext.get(&format!("{addon}/{CLIP_SETTINGS}")) {
        Some(own) => BASE64.decode(own).ok(),
        // The look from when the app drew the overlay itself, as the host reads it too.
        None => sidecar
            .overlay
            .as_ref()
            .and_then(|own| of_addon::values(addon, own))
            .map(|own| encode(&own)),
    };
    own.and_then(|own| decode(&own).ok()).unwrap_or_default()
}

/// Whether a layer's look can be set beside a clip.
pub(super) fn has_look(addon: Option<&AddonState>) -> bool {
    let settings = addon.map(|addon| addon.package.setup.settings.as_slice()).unwrap_or_default();
    settings.iter().any(|own| own.is_per_game && !own.is_hidden)
}

/// The rows of the look in `rect` (module doc), below the head and the clip's facts.
pub(super) fn show(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    let Some(places) = stage.painter.as_ref().map(|painter| painter.places) else { return };
    let Some(open) = stage.session.looks.open.clone() else { return };
    let addons = places.addons();
    let Some(addon) = addons.iter().find(|own| own.package.id == open.addon) else { return };
    let is_new = std::mem::take(&mut stage.session.looks.is_new);
    ui_widgets::within(ui, rect, |ui| {
        detail_scroll(ui, rect, "viewer layer look", is_new).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(rect.width());
            rows(ui, stage, addon);
            pages(ui, stage, addon);
            ui.add_space(tokens::SPACE_L);
        });
    });
}

fn rows(ui: &mut Ui, stage: &mut Stage<'_>, addon: &AddonState) {
    let id = addon.package.id.as_str();
    let sidecar = &stage.session.entry.sidecar;
    let game = sidecar.game.as_str().to_owned();
    let own = stage.session.looks.own.get(id).cloned().unwrap_or_else(|| in_file(sidecar, id));
    let scope = stage.session.choice.scope();
    let of_game = addon.games.get(&game).and_then(|own| decode::<SettingValues>(&own.0).ok());
    let (set, whom) = match scope {
        Whose::Clip => (own.clone(), For::Clip(ClipId(stage.session.entry.id.as_u128()))),
        Whose::Game => (of_game.unwrap_or_default(), For::Game(&game)),
        Whose::All => (decode(&addon.settings.0).unwrap_or_default(), For::All),
    };
    let values = match scope {
        Whose::Clip => form::standing(addon, Some(&game), Some(&own)),
        Whose::Game => form::standing(addon, Some(&game), None),
        Whose::All => form::standing(addon, None, None),
    };
    let settings = addon.package.setup.settings.iter();
    let shown = settings.filter(|own| own.is_per_game && !own.is_hidden);
    let shown: Vec<_> = shown.filter(|own| form::matters(own, &values)).collect();
    let keys = || addon.package.setup.settings.iter().filter(|own| own.is_per_game);

    let is_set = scope != Whose::All && keys().any(|own| set.contains_key(&own.key));
    let mut changed: Vec<(String, Option<SettingValue>)> = Vec::new();
    if choice::whose(ui, stage, is_set) {
        changed.extend(keys().map(|own| (own.key.clone(), None)));
    }
    let owner = format!("{id} {scope:?}");
    let mut group = "";
    for setting in shown {
        if setting.group != group {
            group = &setting.group;
            heading(ui, group);
        }
        let drafts = &mut stage.session.looks.drafts;
        let value = line(ui, drafts, (&owner, setting), values.get(&setting.key));
        changed.extend(value.map(|value| (setting.key.clone(), Some(value))));
    }
    if changed.is_empty() {
        return;
    }
    if scope == Whose::Clip {
        let mut all = own;
        for (key, value) in changed {
            match value {
                Some(value) => drop(all.insert(key, value)),
                None => drop(all.remove(&key)),
            }
        }
        let whole = all.iter().map(|(key, value)| (key.clone(), Some(value.clone()))).collect();
        stage.session.looks.own.insert(id.to_owned(), all);
        save(stage, id, whom, &whole);
    } else {
        save(stage, id, whom, &changed.into_iter().collect());
    }
}

/// The name of a group over its rows.
fn heading(ui: &mut Ui, group: &str) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    ui.add_space(tokens::SPACE_S);
    let size = vec2(ui.available_width(), tokens::CONTROL_HEIGHT_SMALL);
    let (line, _) = ui.allocate_exact_size(size, Sense::hover());
    ui_widgets::within(ui, line.shrink2(vec2(SIDE_PAD, 0.0)), |ui| {
        parts::words(ui, group, (TypeRole::Small.font(), ink), line.width());
    });
}

/// One setting: its name, with the hint under the pointer, and its control at the right end; the
/// value the user gave it.
fn line(
    ui: &mut Ui,
    drafts: &mut Drafts,
    (owner, setting): (&str, &Setting),
    value: Option<&SettingValue>,
) -> Option<SettingValue> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), DETAIL_ROW), Sense::hover());
    let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
    let (given, left) = ui_widgets::within(ui, inner, |ui| {
        let layout = Layout::right_to_left(Align::Center);
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let given = form::control(ui, drafts, (owner, setting), value, CONTROL);
            (given, ui.min_rect().left())
        })
        .inner
    });
    let room = Rect::from_min_max(inner.min, pos2(left, inner.bottom()));
    ui_widgets::within(ui, room, |ui| ui.horizontal_centered(|ui| name(ui, setting, room.width())));
    given
}

fn name(ui: &mut Ui, setting: &Setting, width: f32) {
    let ink = theme::palette(ui.ctx()).text_primary;
    let words = parts::words(ui, &setting.label, (TypeRole::Body.font(), ink), width - GAP);
    if !setting.hint.is_empty() {
        let id = Id::unique(("layer look hint", &setting.key));
        ui.interact(words, id, Sense::hover()).on_hover_text(&setting.hint);
    }
}

fn save(
    stage: &Stage<'_>,
    addon: &str,
    whom: For<'_>,
    values: &BTreeMap<String, Option<SettingValue>>,
) {
    if let Some(painter) = stage.painter.as_ref() {
        painter.places.save_settings(addon, whom, values);
    }
}

/// The add-on's own pages of settings, each a button.
fn pages(ui: &mut Ui, stage: &mut Stage<'_>, addon: &AddonState) {
    let pages = addon.package.setup.contributions.iter().filter(|own| own.place == Place::Settings);
    for page in pages {
        ui.add_space(GAP);
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), tokens::ROW_CONTROL), Sense::hover());
        let inner = rect.shrink2(vec2(SIDE_PAD, 0.0));
        let named = if page.title.is_empty() { &addon.package.name } else { &page.title };
        let opens = ui_widgets::within(ui, inner, |ui| {
            let tip = t!("layers.open_page");
            ui.horizontal_centered(|ui| Button::secondary(named).tooltip(tip).show(ui).clicked())
                .inner
        });
        if opens {
            stage.intents.push(Intent::OpenPage(addon.package.id.clone(), page.id.clone()));
        }
    }
}
