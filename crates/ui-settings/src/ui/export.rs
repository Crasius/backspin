//! Settings, Export: the presets the Export menu offers and what happens when an export is done.
//!
//! - **The line**: two columns as every settings page has them (`super::columns`), 24 apart;
//!   left "Presets" over "When an export is done", right the chosen preset over "What you get".
//!   Under two columns' width they stack in that order.
//! - **Presets** ([`list`]): the list in the menu's order, the chosen row lit with its chevron;
//!   a row's grip drags it to another place, and Alt+Up and Alt+Down move the focused row
//!   (the drag's keyboard way). "New preset" at the list's foot (a copy of Compact, chosen, its
//!   Name field focused), "Restore the shipped ones" in the card's head. After a Delete a line
//!   under the list names the preset with Undo; it stays until Undo or the list's next change
//!   (the page cannot raise the app's toasts, so the Undo stands where the list is).
//! - **The chosen preset** ([`preset`]): Name, Limit, its value, Picture and Frame rate; More folds
//!   Codec (only what the graphics card encodes, once a recorder named it; all three before),
//!   Sound, Sound quality and Input overlay into one line; then Duplicate, Reset (a shipped preset
//!   the user changed) and Delete, which removes at once (no question: a preset is a few values,
//!   and Undo brings it back).
//! - **What you get** ([`get`]): four lengths of a 1440p clip at 120 fps and what the preset
//!   makes of each (`logic::export::what_you_get`), live with every change.
//! - **When an export is done** ([`done`]): the folder's count and size with Empty in the head,
//!   the Exports folder with Change and Open, the switch "Open the folder".
//!
//! Every change saves at once (`crate::save`); a typed name saves [`crate::SAVE_DELAY`] after the
//! last key. A running export keeps the values it was asked with.

mod done;
mod get;
mod list;
mod preset;

use std::sync::mpsc::Receiver;

use bsp_model::settings::{ExportPreset, Limit, PresetId};
use egui::accesskit::Role;
use egui::{CornerRadius, Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use ui_base::platform::PickedFolder;
use ui_base::runtime::Spawner;
use ui_theme::text;
use ui_theme::theme::{
    self,
    tokens::{self, TypeRole},
};
use ui_widgets::controls::{buttons, chips};
use ui_widgets::layout::panel;

use super::{CARD_MIN, COLUMN_GAP, columns};
use crate::disk::export_folder::FolderReader;
use crate::logic::fields::{Field, Tone};
use crate::page::SettingsPage;
use crate::save::When;

/// A card's head with an action at its right: 36 high, as `super::card`'s.
const HEAD: f32 = super::card::HEAD;
const PAD_X: f32 = tokens::SPACE_L;

/// What the section remembers between frames.
pub(crate) struct ExportView {
    /// The chosen preset, by id, so a reorder keeps it; the first while none is.
    pub chosen: Option<PresetId>,
    /// What the Name field holds while the user types, for the preset of this id.
    pub name: Option<(PresetId, String)>,
    /// The Name field takes the focus on its next frame (New preset).
    pub focus_name: bool,
    /// More is open.
    pub more: bool,
    /// The preset deleted last and its place, for Undo.
    pub deleted: Option<(usize, ExportPreset)>,
    /// The value of the limit kind the chosen preset left, to switch back to it.
    pub parked: Option<(PresetId, Limit)>,
    /// The row a drag holds, by its place.
    pub drag: Option<usize>,
    /// Where the folder picker's answer arrives while it stands open (Change).
    pub picking: Option<Receiver<PickedFolder>>,
    /// The Exports folder's use and its Empty (`crate::disk::export_folder`).
    pub folder: FolderReader,
    /// Empty's question: open, and whether it opened this frame.
    pub asking: Option<bool>,
}

impl ExportView {
    pub(crate) fn new(spawner: Spawner) -> Self {
        Self {
            chosen: None,
            name: None,
            focus_name: false,
            more: false,
            deleted: None,
            parked: None,
            drag: None,
            picking: None,
            folder: FolderReader::new(spawner),
            asking: None,
        }
    }
}

/// The section under its page head (module doc).
pub(crate) fn show(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    done::take_picked(page, now);
    let folder = done::folder(page);
    page.view.export.folder.want(ui.ctx(), &folder, now);
    columns(
        ui,
        page,
        CARD_MIN,
        |ui, page: &mut SettingsPage| {
            list::show(ui, page, now);
            ui.add_space(COLUMN_GAP);
            done::show(ui, page, now);
        },
        Some(|ui: &mut Ui, page: &mut SettingsPage| {
            if let Some(at) = chosen(page) {
                preset::show(ui, page, at, now);
                ui.add_space(COLUMN_GAP);
                get::show(ui, &page.draft.export.presets[at]);
            } else {
                preset::none(ui);
            }
        }),
    );
    done::question(ui, page, now);
}

/// Settings, Export with `preset` chosen (or the one chosen last): "Edit presets…" from an Export
/// menu and "Edit preset" from a failed export; the page the shell opens for it.
pub fn open_export(page: &mut SettingsPage, preset: Option<&PresetId>) -> crate::Page {
    if let Some(id) = preset {
        page.view.export.chosen = Some(id.clone());
    }
    crate::Page::Export
}

/// The place of the chosen preset: the one of [`ExportView::chosen`], else the first.
pub(crate) fn chosen(page: &SettingsPage) -> Option<usize> {
    let presets = &page.draft.export.presets;
    let by_id =
        page.view.export.chosen.as_ref().and_then(|id| presets.iter().position(|p| p.id == *id));
    by_id.or_else(|| (!presets.is_empty()).then_some(0))
}

/// Chooses the preset at `at`, if there is one.
pub(crate) fn choose(page: &mut SettingsPage, at: Option<usize>) {
    page.view.export.chosen =
        at.and_then(|at| page.draft.export.presets.get(at)).map(|p| p.id.clone());
}

/// Saves a change of the presets (module doc).
pub(crate) fn commit(page: &mut SettingsPage, when: When, now: f64) {
    page.commit(Field::Export, when, now);
}

/// A card's head saying `words` with an inline `action` (words and accessible name) at its right,
/// enabled or not; true when the user pressed it. The first row under it has no line of its own
/// (`.ch + .row`).
pub(crate) fn head(
    ui: &mut Ui,
    words: &str,
    (action, name): (&str, &str),
    is_enabled: bool,
) -> bool {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    let corner = tokens::RADIUS_MEDIUM - 1;
    let corners = CornerRadius { nw: corner, ne: corner, sw: 0, se: 0 };
    ui.painter().rect_filled(rect, corners, palette.panel_head);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, palette.line_soft));
    let middle = rect.top() + (HEAD - 1.0) / 2.0;
    let action_width = buttons::inline_action_width(ui, action);
    let room = (rect.width() - 2.0 * PAD_X - action_width - tokens::SPACE_S).max(0.0);
    let galley = text::line(ui, words, TypeRole::Small.font(), palette.text_secondary, room);
    let is_cut = galley.elided;
    ui.painter().galley(
        pos2(rect.left() + PAD_X, middle - galley.size().y / 2.0),
        galley,
        palette.text_secondary,
    );
    if is_cut {
        response.on_hover_text(words);
    }
    let right = pos2(rect.right() - PAD_X + tokens::SPACE_S, middle);
    buttons::inline_action(ui, right, (action, name), is_enabled).clicked()
}

/// A row of a card that is not a settings row (a list's row, More, the actions): `height` high
/// with the soft line above it; its rect and the room inside it (`panel::row_inner`).
pub(crate) fn plain_row(ui: &mut Ui, height: f32, sense: Sense) -> (Rect, egui::Response) {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, palette.line_soft));
    (rect, response)
}

/// The message of `field` under a card's rows (a refused folder, a failed save), with its fix:
/// the app's one message line (`panel::message`), as `super::card::Card::message` draws it.
pub(crate) fn message(ui: &mut Ui, page: &mut SettingsPage, field: Field, now: f64) {
    let Some(message) = page.message(field).cloned() else { return };
    let tone = match message.tone {
        Tone::Warning => chips::Tone::Warning,
        Tone::Error => chips::Tone::Error,
    };
    let fix = message.remedy.as_ref().map(|remedy| remedy.label.as_str());
    if panel::message(ui, &message.text, tone, fix) {
        page.fix(field, now);
    }
}

/// The group title of a column's card.
pub(crate) fn title(ui: &mut Ui, words: &str) -> Rect {
    panel::group_title(ui, words).rect
}
