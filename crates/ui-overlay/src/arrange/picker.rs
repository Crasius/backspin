//! The picker inside a layer's pieces (module doc of `super`, The rows): every piece the board has as
//! a small toggle chip, lit while it shows, in the groups and lines of the add-on
//! (`PieceGroup`: letters, numbers, arrows). A click shows or hides the piece; one shown again
//! returns to its place or, when a shown one took it, the nearest free spot. A key outside the
//! capture set carries a dot and says "not recorded" in its name. The 85 caps of a keyboard fit the
//! tray at 1440 by 900 in two columns (the first two groups, the rest) without a search field, and
//! the editor's inspector in one; chips are 26 high.

use backspin_contract::layer::Pieces;
use bsp_model::clip::overlay::KeySet;
use egui::accesskit::Role;
use egui::{Color32, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::layout::row::state_fill;

use super::{Board, Of, is_recorded, toggle};
use crate::layers::LayerOf;
use crate::pieces::{Named, PieceKey};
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

/// One group of the picker: its name and its lines of pieces.
pub(super) type Group = (String, Vec<Vec<PieceKey>>);

/// The groups of the board `pieces`; one with none of its pieces is left out.
pub(super) fn groups(pieces: &Pieces) -> Vec<Group> {
    let line = |ids: &Vec<String>| -> Vec<PieceKey> {
        ids.iter().filter_map(|id| PieceKey::of(pieces, id)).collect()
    };
    let groups = pieces.groups.iter().map(|group| {
        let lines = group.lines.iter().map(line).filter(|line| !line.is_empty());
        (group.label.clone(), lines.collect())
    });
    groups.filter(|(_, lines): &Group| !lines.is_empty()).collect()
}

/// How the picker lays its groups out: one column (the editor's inspector) or two (the tray).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Columns {
    One,
    Two,
}

/// The picker (module doc); a click shows or hides a piece.
pub fn picker<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf, columns: Columns) {
    let (Some(source), Some(of)) = (ctx.source, Of::new(layer)) else { return };
    let Some(picture) = ctx.edit.canvas.fit else { return };
    let chosen = of.shows(ctx);
    let shown = chosen.shown();
    let Some(board) = ctx.edit.texts.board(layer, source) else { return };
    let groups = board.groups.len();
    let mut clicked = None;
    let split = if columns == Columns::Two { 2.min(groups) } else { groups };
    let mut column = |ui: &mut Ui, range: std::ops::Range<usize>| {
        for (name, lines) in &board.groups[range] {
            let recorded = (of.pieces, ctx.recorded);
            chips_of(ui, recorded, (board as &Board, name, lines), shown, &mut clicked);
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
        toggle(ctx, of, picture, key);
    }
}

/// One group of the picker: its name and its lines of chips; a clicked chip's piece goes into
/// `clicked`.
fn chips_of(
    ui: &mut Ui,
    (pieces, recorded): (&Pieces, Option<KeySet>),
    (board, name, lines): (&Board, &str, &[Vec<PieceKey>]),
    shown: &[Named],
    clicked: &mut Option<PieceKey>,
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
            for &key in line {
                let is_on = shown.iter().any(|own| own.key == key);
                let is_recorded = is_recorded(pieces, key, recorded);
                let name = board.name(key, is_recorded);
                let words = board.chips.get(key.index()).map_or("", String::as_str);
                if chip(ui, words, name, (is_on, is_recorded)).clicked() {
                    *clicked = Some(key);
                }
            }
        });
    }
    *ui.spacing_mut() = spacing;
}

/// A piece's chip: `words` on the outline while the piece is hidden, on the light fill while it shows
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
    use bsp_model::clip::overlay::KeyPos;

    use super::*;
    use crate::support::{board, key, mouse_cap};

    /// Every key of the board is in one group, the letters in the board's order and the mouse in
    /// its own.
    #[test]
    fn every_key_is_in_one_group_in_reading_order() {
        let found = groups(board());
        let names: Vec<&str> = found.iter().map(|group| group.0.as_str()).collect();
        let wanted =
            ["Letters", "Numbers and symbols", "Function keys", "Control keys", "Arrows", "Mouse"];
        assert_eq!(names, wanted);
        let all = |group: usize| found[group].1.concat();
        let mut every: Vec<usize> = (0..found.len()).flat_map(all).map(PieceKey::index).collect();
        every.sort_unstable();
        assert_eq!(every, (0..board().all.len()).collect::<Vec<_>>(), "each key once");
        let first = |group: usize| all(group)[0];
        // The letters in the board's rows, a line each.
        let rows: Vec<usize> = found[0].1.iter().map(Vec::len).collect();
        assert_eq!(rows, [10, 9, 7], "Q to P, A to L, Z to M");
        let leads: Vec<PieceKey> = found[0].1.iter().map(|line| line[0]).collect();
        assert_eq!(leads, [KeyPos::Q, KeyPos::A, KeyPos::Z].map(key));
        let digits = &found[1].1[0];
        assert_eq!(digits.len(), 10, "1 to 0 on a line of their own");
        assert_eq!(digits[0], key(KeyPos::DIGIT_1));
        assert_eq!(first(2), key(KeyPos::ESCAPE), "Esc leads the function row");
        assert_eq!(all(4).len(), 4, "the four arrows");
        assert_eq!(first(5), mouse_cap("left"));
        assert!(all(3).contains(&key(KeyPos::LEFT_SHIFT)), "Shift is a control key");
    }
}
