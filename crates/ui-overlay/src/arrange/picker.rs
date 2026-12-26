//! The key picker inside the keys (module doc of `super`, The rows): every key the board knows as a
//! small toggle chip, lit while it shows, in groups a player looks for (letters, numbers, function
//! keys, control keys, arrows, the mouse). The letters stand in the board's rows (Q to P, A to L, Z
//! to M), each on a line of its own, and the digits 1 to 0 on one line before the symbols, so a key
//! is found where the hand knows it. A click shows or hides the key; a key shown again returns to
//! its place or, when a shown cap took it, the nearest free spot. A key outside the capture set
//! carries a dot and says "not recorded" in its name. The board's 85 caps fit the tray at 1440 by
//! 900 in two columns (the letters and digits, the rest) without a search field, and the editor's
//! inspector in one; chips are 26 high.

use bsp_i18n::{Text, text};
use bsp_model::clip::overlay::{CapCell, CapKey};
use egui::accesskit::Role;
use egui::{Color32, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::layout::row::state_fill;

use super::{Board, is_recorded, toggle};
use crate::{Ctx, Target};

/// A chip's height, its padding beside the words, its least width and the room between two chips,
/// in points (26 and 3).
const CHIP: f32 = 26.0;
const PADDING: f32 = 8.0;
const LEAST: f32 = 30.0;
const GAP: f32 = 3.0;
/// The room between the two columns of the tray's picker.
const COLUMN_GAP: f32 = tokens::SPACE_XL;
/// The not-recorded dot: its radius and its distance from the chip's top right corner.
const DOT: f32 = 1.5;
const DOT_INSET: f32 = 4.0;

/// The groups' names, in the order the picker shows them.
const GROUPS: [Text; 6] = [
    text!("picker.letters"),
    text!("picker.numbers"),
    text!("picker.function"),
    text!("picker.control"),
    text!("picker.arrows"),
    text!("picker.mouse"),
];

/// The group of `key` in [`GROUPS`], by its position on the board.
fn group(key: CapKey) -> usize {
    let CapKey::Key(key) = key else { return 5 };
    let code = key.make_code();
    if key.is_extended() {
        return if matches!(code, 0x48 | 0x4B | 0x4D | 0x50) { 4 } else { 3 };
    }
    match code {
        0x10..=0x19 | 0x1E..=0x26 | 0x2C..=0x32 => 0,
        0x02..=0x0D | 0x1A | 0x1B | 0x27 | 0x28 | 0x29 | 0x2B | 0x33..=0x35 => 1,
        0x01 | 0x3B..=0x44 | 0x57 | 0x58 => 2,
        _ => 3,
    }
}

/// One group of the picker: its name and its lines of caps (indices into the board's).
pub(super) type Group = (Text, Vec<Vec<usize>>);

/// Whether `key` is one of the digits 1 to 0.
fn is_digit(key: CapKey) -> bool {
    matches!(key, CapKey::Key(key) if !key.is_extended() && (0x02..=0x0B).contains(&key.make_code()))
}

/// The picker's groups of the board's caps `keys` (indices into it), each in the reading order
/// of the caps' homes `homes`, the mouse in its own order; the letters a line per board row, the
/// digits a line before the symbols, every other group one line that wraps (module doc).
pub(super) fn groups(keys: &[CapKey], homes: &[CapCell]) -> Vec<Group> {
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); GROUPS.len()];
    for (index, key) in keys.iter().enumerate() {
        members[group(*key)].push(index);
    }
    let mut groups = Vec::with_capacity(GROUPS.len());
    for (at, (name, mut caps)) in GROUPS.iter().zip(members).enumerate() {
        if caps.is_empty() {
            continue;
        }
        if at != 5 {
            caps.sort_by_key(|index| (homes[*index].y, homes[*index].x));
        }
        let lines = match at {
            0 => {
                let mut rows: Vec<Vec<usize>> = Vec::new();
                for index in caps {
                    match rows.last_mut() {
                        Some(row) if homes[row[0]].y == homes[index].y => row.push(index),
                        _ => rows.push(vec![index]),
                    }
                }
                rows
            }
            1 => {
                let (digits, symbols) = caps.into_iter().partition(|index| is_digit(keys[*index]));
                vec![digits, symbols]
            }
            _ => vec![caps],
        };
        groups.push((*name, lines));
    }
    groups
}

/// How the picker lays its groups out: one column (the editor's inspector) or two (the tray).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Columns {
    One,
    Two,
}

/// The key picker (module doc); a click shows or hides a key.
pub fn picker<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, columns: Columns) {
    let Some(source) = ctx.source else { return };
    let Some(picture) = ctx.edit.canvas.fit else { return };
    let board = Board::made(&mut ctx.edit.texts.board, &source.overview.names);
    let groups = board.groups.len();
    let shown = ctx.target.overlay().keys.shown();
    let mut clicked = None;
    let split = if columns == Columns::Two { 2.min(groups) } else { groups };
    let mut column = |ui: &mut Ui, range: std::ops::Range<usize>| {
        for (name, lines) in &board.groups[range] {
            chips_of(ui, ctx.recorded, (board as &Board, name.get(), lines), &shown, &mut clicked);
        }
    };
    if split < groups {
        let width = (ui.available_width() - COLUMN_GAP) / 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = COLUMN_GAP;
            ui.allocate_ui(vec2(width, 0.0), |ui| ui.vertical(|ui| column(ui, 0..split)));
            ui.allocate_ui(vec2(width, 0.0), |ui| ui.vertical(|ui| column(ui, split..groups)));
        });
    } else {
        column(ui, 0..groups);
    }
    if let Some(key) = clicked {
        toggle(ctx, picture, key);
    }
}

/// One group of the picker: its name and its lines of chips; a clicked chip's key goes into
/// `clicked`.
fn chips_of(
    ui: &mut Ui,
    recorded: Option<bsp_model::clip::overlay::KeySet>,
    (board, name, lines): (&Board, &str, &[Vec<usize>]),
    shown: &[bsp_model::clip::overlay::Cap],
    clicked: &mut Option<CapKey>,
) {
    let palette = theme::palette(ui.ctx());
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    ui.add_space(tokens::SPACE_XS);
    let font = TypeRole::Small.font();
    let heading = text::line(ui, name, font, palette.text_secondary, ui.available_width());
    ui.label(heading);
    ui.add_space(tokens::SPACE_XS);
    // A wrapped line is as high as the chips, not as a control: the wrapping layout takes its
    // line height from the spacing it starts with.
    let spacing = ui.spacing().clone();
    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
    ui.spacing_mut().interact_size.y = CHIP;
    for line in lines {
        ui.horizontal_wrapped(|ui| {
            for index in line {
                let key = board.keys[*index];
                let is_on = shown.iter().any(|cap| cap.key == key);
                let is_recorded = is_recorded(key, recorded);
                let name = board.name(*index, is_recorded);
                if chip(ui, &board.chips[*index], name, (is_on, is_recorded)).clicked() {
                    *clicked = Some(key);
                }
            }
        });
    }
    *ui.spacing_mut() = spacing;
}

/// A key's chip: `words` on the outline while the key is hidden, on the light fill while it shows
/// (`is_on`), with a dot while it is not recorded; `name` for screen readers, as a check box.
fn chip(ui: &mut Ui, words: &str, name: &str, (is_on, is_recorded): (bool, bool)) -> Response {
    let palette = theme::palette(ui.ctx());
    let font = TypeRole::Chip.font();
    let galley = text::line(ui, words, font, Color32::PLACEHOLDER, f32::INFINITY);
    let size = vec2((galley.size().x + 2.0 * PADDING).max(LEAST), CHIP);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, is_on, name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let resting = if is_on { palette.inverse } else { Color32::TRANSPARENT };
    let fill = state_fill(ui, &response, resting);
    let edge = if is_on { palette.inverse } else { palette.line_strong };
    let painter = ui.painter();
    painter.rect(rect, tokens::RADIUS_TILE, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    let ink = if is_on { palette.on_inverse } else { palette.text_tint };
    painter.galley(rect.center() - galley.size() / 2.0, galley, ink);
    if !is_recorded {
        let at = pos2(rect.right() - DOT_INSET, rect.top() + DOT_INSET);
        let dot = if is_on { palette.on_inverse } else { palette.text_secondary };
        painter.circle_filled(at, DOT, dot);
    }
    ui_widgets::focus::ring_inside(ui, &response, rect, tokens::RADIUS_TILE);
    response.on_hover_text(name)
}

#[cfg(test)]
mod tests {
    use bsp_input::keys::layout;
    use bsp_model::clip::overlay::{KeyPos, MouseCap};

    use super::*;

    /// Every key of the board is in one group, the letters in the board's order and the mouse in
    /// its own.
    #[test]
    fn every_key_is_in_one_group_in_reading_order() {
        let keys: Vec<CapKey> = layout::every_cap().collect();
        let homes: Vec<CapCell> = keys.iter().filter_map(|key| layout::home(*key)).collect();
        let found = groups(&keys, &homes);
        let names: Vec<Text> = found.iter().map(|group| group.0).collect();
        assert_eq!(names, GROUPS);
        let all = |group: usize| found[group].1.concat();
        let total: usize = (0..GROUPS.len()).map(|group| all(group).len()).sum();
        assert_eq!(total, keys.len(), "each key once");
        let first = |group: usize| keys[all(group)[0]];
        // The letters in the board's rows, a line each.
        let rows: Vec<usize> = found[0].1.iter().map(Vec::len).collect();
        assert_eq!(rows, [10, 9, 7], "Q to P, A to L, Z to M");
        let lead = |line: &Vec<usize>| keys[line[0]];
        let leads: Vec<CapKey> = found[0].1.iter().map(lead).collect();
        let (q, a, z) = (KeyPos::Q, KeyPos::A, KeyPos::Z);
        assert_eq!(leads, [CapKey::Key(q), CapKey::Key(a), CapKey::Key(z)]);
        let digits = &found[1].1[0];
        assert_eq!(digits.len(), 10, "1 to 0 on a line of their own");
        assert_eq!(keys[digits[0]], CapKey::Key(KeyPos::DIGIT_1));
        assert_eq!(first(2), CapKey::Key(KeyPos::ESCAPE), "Esc leads the function row");
        assert_eq!(all(4).len(), 4, "the four arrows");
        assert_eq!(first(5), CapKey::Mouse(MouseCap::ALL[0]));
        assert_eq!(group(CapKey::Key(KeyPos::LEFT_SHIFT)), 3, "Shift is a control key");
    }
}
