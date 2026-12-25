//! The chosen preset's card (`super` module doc): its five rows, More and its four, and the
//! actions. The card's title is the preset's name.

use bsp_model::settings::{BITRATE_RANGE, ExportPreset, Limit, SIZE_RANGE, SOUND_BITRATES, Sound};
use egui::accesskit::Role;
use egui::{Align, Layout, Sense, Ui, UiBuilder, WidgetInfo, pos2};
use ui_theme::text;
use ui_theme::theme::{
    self, icons,
    tokens::{self, TypeRole},
};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::{field, number};
use ui_widgets::layout::panel;

use super::{choose, commit, plain_row, title};
use crate::logic::export as logic;
use crate::logic::lists::Choices;
use crate::page::{SettingsPage, encoder};
use crate::save::When;
use crate::ui::card::{self, Card, Words};
use crate::ui::controls;

/// More's row (`min-height: 44px`) and the actions' row (`min-height: 48px`).
const MORE_ROW: f32 = 44.0;
const ACTIONS_ROW: f32 = 48.0;
const LIMITS: [&str; 2] = ["File size", "Bitrate"];
const SOUNDS: [&str; 2] = ["One mixed track", "Separate tracks"];

/// The card of the preset at `at`.
pub(super) fn show(ui: &mut Ui, page: &mut SettingsPage, at: usize, now: f64) {
    let preset = page.draft.export.presets[at].clone();
    title(ui, preset.label());
    let edited = card::card(ui, None, |ui, card| {
        let mut edited = None;
        name_row(ui, page, card, &preset, now);
        edited = edited.or(limit_row(ui, page, card, &preset));
        edited = edited.or(value_row(ui, card, &preset));
        edited = edited.or(picture_row(ui, card, &preset));
        edited = edited.or(rate_row(ui, card, &preset));
        more_row(ui, page, &preset);
        if page.view.export.more {
            edited = edited.or(more_rows(ui, page, card, &preset));
        }
        actions(ui, page, at, now);
        edited
    });
    if let Some(changed) = edited
        && let Some(slot) = page.draft.export.presets.get_mut(at)
    {
        *slot = changed.normalized();
        commit(page, When::Now, now);
    }
}

/// The right column while the list is empty.
pub(super) fn none(ui: &mut Ui) {
    title(ui, "Preset");
    card::card(ui, None, |ui, card| {
        let words = Words::new(
            "No preset chosen",
            Some("Make one with New preset, or restore the shipped ones."),
        );
        card.row(ui, words, tokens::SETTINGS_ROW, |_, _| ());
    });
}

/// Name: typed into a field kept in the view; a name saves a moment after the last key, an empty
/// field keeps the last name and shows it again when the user leaves it.
fn name_row(
    ui: &mut Ui,
    page: &mut SettingsPage,
    card: &mut Card,
    preset: &ExportPreset,
    now: f64,
) {
    let mut text = match &page.view.export.name {
        Some((id, text)) if *id == preset.id => text.clone(),
        _ => preset.label().to_owned(),
    };
    let focus = std::mem::take(&mut page.view.export.focus_name);
    let response = card.row(ui, Words::new("Name", None), tokens::SETTINGS_ROW, |ui, label| {
        let response =
            field::row_text_field(ui, &mut text, ("Preset name", "Name")).labelled_by(label);
        if focus {
            response.request_focus();
            ui_widgets::focus::use_keyboard(ui.ctx());
        }
        response
    });
    if response.changed()
        && let Some(name) = logic::name_of(&text)
        && name != preset.name
        && let Some(slot) = page.draft.export.presets.iter_mut().find(|p| p.id == preset.id)
    {
        slot.name = name;
        commit(page, When::Soon, now);
    }
    // The field keeps what is typed while it has the focus; afterwards it shows the name.
    page.view.export.name = response.has_focus().then(|| (preset.id.clone(), text));
    if response.lost_focus() {
        commit(page, When::Now, now);
    }
}

/// Limit: a file size or a bitrate; the value of the kind left is parked to switch back to.
fn limit_row(
    ui: &mut Ui,
    page: &mut SettingsPage,
    card: &mut Card,
    preset: &ExportPreset,
) -> Option<ExportPreset> {
    let is_size = matches!(preset.limit, Limit::Size(_));
    let words = Words::new("Limit", Some("A file size, or a bitrate."));
    let picked = card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
        controls::segments(ui, &LIMITS, usize::from(!is_size))
    })?;
    let parked =
        page.view.export.parked.take().filter(|(id, _)| *id == preset.id).map(|(_, kept)| kept);
    page.view.export.parked = Some((preset.id.clone(), preset.limit));
    Some(logic::switch_limit(preset, picked == 0, parked))
}

/// "Fits in" (MB) or "Bitrate" (Mbit/s): a number the user steps or types, its unit beside it.
fn value_row(ui: &mut Ui, card: &mut Card, preset: &ExportPreset) -> Option<ExportPreset> {
    let (label, hint, unit, step, decimals) = match preset.limit {
        Limit::Size(_) => ("Fits in", "The file is never larger.", "MB", 5.0, 0),
        Limit::Bitrate(_) => {
            ("Bitrate", "For the largest picture; a smaller one gets its share.", "Mbit/s", 1.0, 1)
        }
    };
    let (low, high) = match preset.limit {
        Limit::Size(_) => (Limit::Size(SIZE_RANGE.0), Limit::Size(SIZE_RANGE.1)),
        Limit::Bitrate(_) => (Limit::Bitrate(BITRATE_RANGE.0), Limit::Bitrate(BITRATE_RANGE.1)),
    };
    let (low, high) = (logic::limit_value(low), logic::limit_value(high));
    let signs = (format!("Lower {label}"), format!("Higher {label}"));
    let typed = card.row(ui, Words::new(label, Some(hint)), tokens::SETTINGS_ROW, |ui, row| {
        unit_words(ui, unit);
        let shown = number::Number {
            value: logic::limit_value(preset.limit),
            range: (low, high),
            step,
            decimals,
            name: label,
            signs: (&signs.0, &signs.1),
        };
        let typed = number::number(ui, &shown, tokens::ROW_STEPPER_WIDTH);
        // The editor's id as `number` makes it: the row's label names it too.
        let editor = ui.make_persistent_id(("ui_widgets number", label)).with("value");
        ui.ctx().accesskit_node_builder(editor, |node| node.push_labelled_by(row.accesskit_id()));
        typed
    })?;
    let limit = logic::with_value(preset.limit, typed);
    (limit != preset.limit).then(|| ExportPreset { limit, ..preset.clone() })
}

/// A number's unit beside it, in the field's ink.
fn unit_words(ui: &mut Ui, unit: &str) {
    let palette = theme::palette(ui.ctx());
    let galley = text::line(ui, unit, TypeRole::Body.font(), palette.text_secondary, f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, unit));
    ui.painter().galley(rect.min, galley, palette.text_secondary);
}

/// Picture: "as it fits" only under a size limit.
fn picture_row(ui: &mut Ui, card: &mut Card, preset: &ExportPreset) -> Option<ExportPreset> {
    let values = logic::pictures(preset.limit);
    let choices = Choices::of(&values, &preset.picture, |picture| picture.label().to_owned());
    let hint = if preset.picture == bsp_model::settings::Picture::AsItFits {
        "As it fits: the largest that still looks clean."
    } else {
        "Never larger than the clip."
    };
    let picked =
        card.row(ui, Words::new("Picture", Some(hint)), tokens::SETTINGS_ROW, |ui, label| {
            controls::dropdown(ui, &choices, ("Picture", label), tokens::PANEL_DROPDOWN_WIDTH)
        })?;
    Some(ExportPreset { picture: *values.get(picked)?, ..preset.clone() })
}

/// Frame rate: at most this; "as it fits" only under a size limit.
fn rate_row(ui: &mut Ui, card: &mut Card, preset: &ExportPreset) -> Option<ExportPreset> {
    let values = logic::rates(preset.limit);
    let choices = Choices::of(&values, &preset.frame_rate, |rate| rate.label().to_owned());
    let picked =
        card.row(ui, Words::new("Frame rate", None), tokens::SETTINGS_ROW, |ui, label| {
            controls::dropdown(ui, &choices, ("Frame rate", label), tokens::PANEL_DROPDOWN_WIDTH)
        })?;
    Some(ExportPreset { frame_rate: *values.get(picked)?, ..preset.clone() })
}

/// More: a chevron and "More" that open the four rows behind it, and while it is folded the line
/// of what they hold.
fn more_row(ui: &mut Ui, page: &mut SettingsPage, preset: &ExportPreset) {
    let palette = theme::palette(ui.ctx());
    let (rect, _) = plain_row(ui, MORE_ROW, Sense::hover());
    let is_open = page.view.export.more;
    let inner = panel::row_inner(rect, true);
    let words = text::line(ui, "More", TypeRole::Body.font(), palette.text_strong, f32::INFINITY);
    let width = tokens::ICON + tokens::GAP_6 + words.size().x;
    let hit = egui::Rect::from_min_size(
        pos2(inner.left(), inner.center().y - tokens::ROW_CONTROL / 2.0),
        egui::vec2(width, tokens::ROW_CONTROL),
    );
    let response = ui.interact(hit, ui.make_persistent_id("export more"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "More"));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_expanded(is_open));
    let ink = if response.hovered() { palette.text_primary } else { palette.text_strong };
    let icon = if is_open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
    let center = pos2(hit.left() + tokens::ICON / 2.0, hit.center().y);
    ui_widgets::glyph::paint(ui, icon, center, tokens::ICON, ink);
    let at = pos2(hit.left() + tokens::ICON + tokens::GAP_6, hit.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    ui_widgets::focus::ring_control(ui, &response, hit.expand(2.0));
    if response.clicked() {
        page.view.export.more = !is_open;
    }
    if !is_open {
        let room = (inner.right() - hit.right() - tokens::SPACE_M).max(0.0);
        let summary = logic::more_summary(preset);
        let line = text::line(ui, &summary, TypeRole::Small.font(), palette.text_secondary, room);
        let place = egui::Rect::from_min_size(
            pos2(inner.right() - line.size().x, inner.center().y - line.size().y / 2.0),
            line.size(),
        );
        let node = ui.interact(place, ui.make_persistent_id("export more summary"), Sense::hover());
        node.widget_info(|| WidgetInfo::labeled(Role::Label, true, summary.as_str()));
        let is_cut = line.elided;
        ui.painter().galley(place.min, line, palette.text_secondary);
        if is_cut {
            node.on_hover_text(summary);
        }
    }
}

/// The four rows behind More.
fn more_rows(
    ui: &mut Ui,
    page: &SettingsPage,
    card: &mut Card,
    preset: &ExportPreset,
) -> Option<ExportPreset> {
    let mut edited = None;
    let codecs = encoder::codecs(page);
    let choices = Choices::of(&codecs, &preset.codec, |codec| codec.label().to_owned());
    let words = Words::new("Codec", Some("H.264 plays everywhere."));
    if let Some(picked) = card.row(ui, words, tokens::SETTINGS_ROW, |ui, label| {
        controls::dropdown(ui, &choices, ("Codec", label), tokens::PANEL_DROPDOWN_WIDTH)
    }) && let Some(codec) = codecs.get(picked)
    {
        edited = Some(ExportPreset { codec: *codec, ..preset.clone() });
    }
    let words = Words::new("Sound", Some("Most players play only the first track."));
    let at = Sound::ALL.iter().position(|sound| *sound == preset.sound).unwrap_or(0);
    if let Some(picked) =
        card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| controls::segments(ui, &SOUNDS, at))
        && let Some(sound) = Sound::ALL.get(picked)
    {
        edited = Some(ExportPreset { sound: *sound, ..preset.clone() });
    }
    let is_mixed = preset.sound == Sound::Mixed;
    let hint = (!is_mixed).then_some("Only for one mixed track.");
    let choices = Choices::of(&SOUND_BITRATES, &preset.sound_bitrate, |rate| {
        format!("{} kbit/s", rate.as_bps() / 1_000)
    });
    if let Some(picked) =
        card.row(ui, Words::new("Sound quality", hint), tokens::SETTINGS_ROW, |ui, label| {
            if !is_mixed {
                ui.disable();
            }
            controls::dropdown(ui, &choices, ("Sound quality", label), tokens::PANEL_DROPDOWN_WIDTH)
        })
        && let Some(rate) = SOUND_BITRATES.get(picked)
    {
        edited = Some(ExportPreset { sound_bitrate: *rate, ..preset.clone() });
    }
    let words = Words::new("Input overlay", Some("Burnt into the picture when the clip shows it."));
    let mut overlay = preset.overlay;
    if card.row(ui, words, tokens::SETTINGS_ROW, |ui, label| {
        controls::switch(ui, &mut overlay, ("Input overlay", label))
    }) {
        edited = Some(ExportPreset { overlay, ..preset.clone() });
    }
    edited
}

/// Duplicate, Reset and Delete (module doc of `super`).
fn actions(ui: &mut Ui, page: &mut SettingsPage, at: usize, now: f64) {
    let offers = logic::offers(&page.draft.export, Some(at));
    let name = page.draft.export.presets[at].name.clone();
    let (rect, _) = plain_row(ui, ACTIONS_ROW, Sense::hover());
    // The actions stand 8 in from the row's padding (`.act`'s own 8).
    let inner = panel::row_inner(rect, true).expand2(egui::vec2(tokens::SPACE_S, 0.0));
    let mut left =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    left.spacing_mut().item_spacing.x = tokens::SPACE_XS;
    let duplicate = enabled(&mut left, offers.add, |ui| {
        Button::subtle("Duplicate").named(&format!("Duplicate {name}")).show(ui)
    });
    let reset = enabled(&mut left, offers.reset, |ui| {
        Button::subtle("Reset").named(&format!("Reset {name}")).show(ui)
    });
    let mut right =
        ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    let delete = Button::subtle("Delete").named(&format!("Delete {name}")).show(&mut right);
    let reset = if offers.reset {
        reset
    } else {
        reset.on_disabled_hover_text("Only a shipped preset you changed goes back.")
    };
    if duplicate.clicked() {
        let copy = page.draft.export.duplicate(at);
        choose(page, copy);
        page.view.export.deleted = None;
        commit(page, When::Now, now);
    } else if reset.clicked() {
        page.draft.export.reset(at);
        page.view.export.deleted = None;
        commit(page, When::Now, now);
    } else if delete.clicked()
        && let Some((place, gone)) = page.draft.export.delete(at)
    {
        choose(page, logic::chosen_after_delete(page.draft.export.presets.len(), place));
        page.view.export.deleted = Some((place, gone));
        commit(page, When::Now, now);
    }
}

/// `add` drawn enabled or not; its response.
fn enabled(
    ui: &mut Ui,
    is_on: bool,
    add: impl FnOnce(&mut Ui) -> egui::Response,
) -> egui::Response {
    ui.add_enabled_ui(is_on, add).inner
}
