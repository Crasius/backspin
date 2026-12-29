//! The storage rows at the top of the popover's foot (module doc of `super::super`, Storage): one
//! button per storage, its name at the left and at the right end what of its space is used, or in
//! the warning ink that it is full. The words are laid out first and a long name gives way to them
//! (UL-05).

use egui::accesskit::Role;
use egui::{Rect, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::Palette;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_widgets::focus;

use super::super::space::SpaceRow;
use super::{LABEL_GAP, ROW, ROW_PAD, RULE, id, row_fill};

/// The rows with the line over them; nothing without a row.
pub fn height(rows: &[SpaceRow]) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a row per installed storage")]
    let lines = rows.len() as f32;
    if rows.is_empty() { 0.0 } else { RULE + lines * ROW }
}

/// Draws `rows` from the top of `rect`; the add-on whose row was clicked, by its place in the
/// host's list.
pub fn show(ui: &Ui, rect: Rect, rows: &[SpaceRow], palette: &Palette) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    ui.painter().hline(rect.x_range(), rect.top() + RULE / 2.0, Stroke::new(1.0, palette.line));
    let mut at = Rect::from_min_size(pos2(rect.left(), rect.top() + RULE), vec2(rect.width(), ROW));
    let mut asked = None;
    for shown in rows {
        if row(ui, at, shown, palette) {
            asked = Some(shown.id.clone());
        }
        at = at.translate(vec2(0.0, ROW));
    }
    asked
}

fn row(ui: &Ui, rect: Rect, shown: &SpaceRow, palette: &Palette) -> bool {
    let response = ui.interact(rect, id().with(("space", &shown.id)), Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, &shown.name);
        info.current_text_value = Some(shown.words.clone());
        info
    });
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, row_fill(&response, palette));
    let inner = rect.shrink2(vec2(ROW_PAD, 0.0));
    let ink = if shown.is_full { palette.warning } else { palette.text_secondary };
    let words = text::line(ui, &shown.words, TypeRole::Body.font(), ink, inner.width());
    let room = (inner.width() - words.size().x - LABEL_GAP).max(0.0);
    let name = text::line(ui, &shown.name, TypeRole::Body.font(), palette.text_control, room);
    let is_cut = name.elided;
    let middle = rect.center().y;
    let words_at = pos2(inner.right() - words.size().x, middle - words.size().y / 2.0);
    ui.painter().galley(words_at, words, ink);
    let name_at = pos2(inner.left(), middle - name.size().y / 2.0);
    ui.painter().galley(name_at, name, palette.text_control);
    focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    let is_clicked = response.clicked();
    if is_cut {
        response.on_hover_text(&shown.name);
    }
    is_clicked
}
