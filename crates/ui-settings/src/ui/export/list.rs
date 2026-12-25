//! "Presets": the list in the Export menu's order (`super` module doc).
//!
//! A row is 56 high: the grip, the preset's name (14/500) over its summary (12, secondary), and
//! on the chosen one the control fill and the chevron. A click chooses it; a drag past egui's
//! threshold moves it, the gap it lands in drawn as an accent line; Alt+Up and Alt+Down move
//! the focused row. The grip is six dots painted on the row (the icon set has no grip yet).

use bsp_i18n::{Text, t, text};
use bsp_model::settings::{ExportPreset, MAX_PRESETS};
use egui::accesskit::Role;
use egui::{Color32, CursorIcon, Key, Modifiers, Pos2, Sense, Stroke, Ui, WidgetInfo, pos2};
use ui_theme::text;
use ui_theme::theme::{
    self, icons,
    tokens::{self, TypeRole},
};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::layout::{panel, row};

use super::{choose, chosen, commit, head, plain_row, title};
use crate::logic::export::{self as logic, Offers};
use crate::logic::fields::Field;
use crate::page::SettingsPage;
use crate::save::When;

const HEAD_WORDS: Text = text!("export.list_head");
const RESTORE: Text = text!("export.restore");
const NEW: Text = text!("export.new");
const PAD_X: f32 = tokens::SPACE_L;
/// The grip's dots: their radius and the distance between their centres (ours, in the icon
/// set's 16 px slot).
const DOT: f32 = 1.5;
const DOT_STEP: f32 = 5.0;
/// The accent line of the gap a drag lands in.
const DROP_LINE: f32 = 2.0;

/// The card (module doc).
pub(super) fn show(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    title(ui, t!("group.presets"));
    let at = chosen(page);
    let offers = logic::offers(&page.draft.export, at);
    super::super::card::card(ui, None, |ui, _| {
        if head(ui, HEAD_WORDS.get(), (RESTORE.get(), t!("export.restore_name")), offers.restore) {
            page.draft.export.restore_shipped();
            page.view.export.deleted = None;
            commit(page, When::Now, now);
        }
        rows(ui, page, at, now);
        foot(ui, page, offers, now);
        undo(ui, page, now);
        super::message(ui, page, Field::Export, now);
    });
}

/// The presets' rows and their drag (module doc).
fn rows(ui: &mut Ui, page: &mut SettingsPage, at: Option<usize>, now: f64) {
    let presets = page.draft.export.presets.clone();
    if presets.is_empty() {
        let (rect, _) = plain_row(ui, tokens::SETTINGS_ROW, Sense::hover());
        let palette = theme::palette(ui.ctx());
        let words = t!("export.no_presets");
        let galley =
            text::line(ui, words, TypeRole::Body.font(), palette.text_secondary, rect.width());
        ui.painter().galley(
            pos2(rect.left() + PAD_X, rect.center().y - galley.size().y / 2.0),
            galley,
            palette.text_secondary,
        );
        return;
    }
    let mut middles = Vec::with_capacity(presets.len());
    let mut edges = Vec::with_capacity(presets.len() + 1);
    let mut moved = None;
    let mut dropped = None;
    for (index, preset) in presets.iter().enumerate() {
        let response = preset_row(ui, preset, at == Some(index));
        middles.push(response.rect.center().y);
        if index == 0 {
            edges.push(response.rect.top());
        }
        edges.push(response.rect.bottom());
        if response.clicked() {
            choose(page, Some(index));
        }
        if response.drag_started() {
            page.view.export.drag = Some(index);
            choose(page, Some(index));
        }
        if response.drag_stopped() && page.view.export.drag == Some(index) {
            let pointer = response.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos());
            dropped = pointer.map(|pointer| (index, pointer));
            page.view.export.drag = None;
        }
        if response.has_focus() {
            let up = ui.input_mut(|input| input.consume_key(Modifiers::ALT, Key::ArrowUp));
            let down = ui.input_mut(|input| input.consume_key(Modifiers::ALT, Key::ArrowDown));
            if up && index > 0 {
                moved = Some((index, index - 1));
            } else if down && index + 1 < presets.len() {
                moved = Some((index, index + 1));
            }
        }
    }
    if let Some(from) = page.view.export.drag {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if let Some(pointer) = ui.ctx().pointer_latest_pos() {
            drop_line(ui, &edges, logic::drop_slot(&middles, pointer.y), from);
        }
    }
    if let Some((from, pointer)) = dropped {
        moved = logic::moved_to(from, logic::drop_slot(&middles, pointer.y)).map(|to| (from, to));
    }
    if let Some((from, to)) = moved {
        page.draft.export.move_preset(from, to);
        page.view.export.deleted = None;
        commit(page, When::Now, now);
        if let Some(id) = page.draft.export.presets.get(to).map(|p| p.id.clone()) {
            let focus = ui.make_persistent_id(("export preset", id.as_str()));
            ui.memory_mut(|memory| memory.request_focus(focus));
        }
    }
}

/// One preset's row (module doc).
fn preset_row(ui: &mut Ui, preset: &ExportPreset, is_chosen: bool) -> egui::Response {
    let palette = theme::palette(ui.ctx());
    let id = ui.make_persistent_id(("export preset", preset.id.as_str()));
    let (rect, _) = plain_row(ui, tokens::SETTINGS_ROW, Sense::hover());
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let name = preset.name.as_str();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    ui.ctx().accesskit_node_builder(response.id, |node| node.set_selected(is_chosen));
    let fill = if is_chosen {
        palette.control
    } else {
        row::state_fill(ui, &response, Color32::TRANSPARENT)
    };
    // Inside the line above it, so the line stays.
    let body = egui::Rect::from_min_max(pos2(rect.left(), rect.top() + 1.0), rect.max);
    ui.painter().rect_filled(body, 0, fill);
    let middle = body.center().y;
    grip(ui, pos2(rect.left() + PAD_X + tokens::ICON / 2.0, middle), palette.text_faint);
    let left = rect.left() + PAD_X + tokens::ICON + tokens::SPACE_M;
    let right = rect.right() - PAD_X - if is_chosen { tokens::ICON + tokens::SPACE_M } else { 0.0 };
    let room = (right - left).max(0.0);
    let label = text::line(ui, name, TypeRole::Label.font(), palette.text_primary, room);
    let summary = logic::summary(preset);
    let hint = text::line(ui, &summary, TypeRole::Small.font(), palette.text_secondary, room);
    let cut = label.elided || hint.elided;
    let top = middle - (label.size().y + 3.0 + hint.size().y) / 2.0;
    let below = top + label.size().y + 3.0;
    ui.painter().galley(pos2(left, top), label, palette.text_primary);
    let hint_rect = egui::Rect::from_min_size(pos2(left, below), hint.size());
    let words = ui.interact(hint_rect, id.with("summary"), Sense::hover());
    words.widget_info(|| WidgetInfo::labeled(Role::Label, true, summary.as_str()));
    ui.painter().galley(hint_rect.min, hint, palette.text_secondary);
    if is_chosen {
        let center = pos2(rect.right() - PAD_X - tokens::ICON / 2.0, middle);
        ui_widgets::glyph::paint(
            ui,
            icons::CARET_RIGHT,
            center,
            tokens::ICON,
            palette.text_secondary,
        );
    }
    ui_widgets::focus::ring_inside(ui, &response, body, 0);
    if cut {
        return response.on_hover_text(format!("{name}\n{summary}"));
    }
    response.on_hover_text(t!("export.drag"))
}

/// The grip's two columns of three dots around `center`.
fn grip(ui: &Ui, center: Pos2, color: Color32) {
    for column in [-0.5, 0.5] {
        for line in [-1.0, 0.0, 1.0] {
            let at = pos2(center.x + column * DOT_STEP, center.y + line * DOT_STEP);
            ui.painter().circle_filled(at, DOT, color);
        }
    }
}

/// The accent line in the gap `slot` a drag of the row at `from` lands in; none in the row's own
/// gaps, where it stays.
fn drop_line(ui: &Ui, edges: &[f32], slot: usize, from: usize) {
    if logic::moved_to(from, slot).is_none() {
        return;
    }
    let Some(y) = edges.get(slot) else { return };
    let palette = theme::palette(ui.ctx());
    let x = ui.min_rect().x_range();
    ui.painter().hline(x, *y, Stroke::new(DROP_LINE, palette.accent));
}

/// "New preset" at the list's foot.
fn foot(ui: &mut Ui, page: &mut SettingsPage, offers: Offers, now: f64) {
    let (rect, _) = plain_row(ui, tokens::SETTINGS_ROW, Sense::hover());
    let inner = panel::row_inner(rect, true);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if !offers.add {
        child.disable();
    }
    let pressed = Button::secondary(NEW.get()).show(&mut child);
    let full = t!("export.most", count = MAX_PRESETS);
    let pressed = if offers.add { pressed } else { pressed.on_disabled_hover_text(full) };
    if pressed.clicked() {
        let added = page.draft.export.add_new();
        choose(page, added);
        page.view.export.focus_name = true;
        page.view.export.deleted = None;
        commit(page, When::Now, now);
    }
}

/// The line after a Delete, with Undo (module doc).
fn undo(ui: &mut Ui, page: &mut SettingsPage, now: f64) {
    let Some((at, preset)) = page.view.export.deleted.clone() else { return };
    if panel::message(
        ui,
        &logic::deleted_words(&preset.name),
        Tone::Neutral,
        Some(t!("button.undo")),
    ) {
        page.view.export.deleted = None;
        let back = page.draft.export.undo_delete(at, preset);
        choose(page, back);
        commit(page, When::Now, now);
    }
}
