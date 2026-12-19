//! Rows: the plates of custom-painted clickable rows and cards (eased hover, an immediate pressed
//! tint, an animated selection), and the layouts inside rows: [`with_trailing`] for text that
//! shares the line with buttons (UL-05) and [`centered_lines`] for a block of lines beside a
//! centred mark (UL-01).

use egui::{Align, Color32, Layout, Rect, Response, Ui, UiBuilder, pos2, vec2};
use ui_theme::theme::{self, motion};

/// Width of the accent bar marking the selected row of a list.
const INDICATOR_WIDTH: f32 = 3.0;

/// 0..1, easing in while the pointer is over `response` and out after it leaves.
pub fn hover_amount(ui: &Ui, response: &Response) -> f32 {
    let is_hovered = response.hovered() && response.enabled();
    motion::fade(ui.ctx(), response.id.with("row hover"), is_hovered, motion::FAST)
}

/// `rest` blended towards the hover tint while hovered, the pressed tint while held.
pub fn state_fill(ui: &Ui, response: &Response, rest: Color32) -> Color32 {
    let palette = theme::palette(ui.ctx());
    if response.enabled() && response.is_pointer_button_down_on() {
        return rest.blend(palette.pressed);
    }
    let hover = hover_amount(ui, response);
    if hover <= 0.0 {
        return rest;
    }
    rest.blend(palette.hover.gamma_multiply(hover))
}

/// A full-width list row's plate: the hover and pressed tints, and while selected the selection
/// fill with an accent bar on the left edge that grows in from the middle.
pub fn list_background(ui: &Ui, response: &Response, rect: Rect, is_selected: bool) {
    let palette = theme::palette(ui.ctx());
    let id = response.id.with("row selected");
    let selected = motion::fade(ui.ctx(), id, is_selected, motion::MEDIUM);
    let resting = Color32::TRANSPARENT.lerp_to_gamma(palette.selection, selected);
    let fill = state_fill(ui, response, resting);
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 0, fill);
    }
    if selected > 0.0 {
        let center = pos2(rect.left() + INDICATOR_WIDTH / 2.0, rect.center().y);
        let bar = Rect::from_center_size(center, vec2(INDICATOR_WIDTH, rect.height() * selected));
        ui.painter().rect_filled(bar, 0, palette.accent.gamma_multiply(selected));
    }
}

/// A row whose `trailing` part (buttons, counts; added right to left, the first one rightmost)
/// is laid out first, and whose `leading` part (left to right) gets the width that is left, so
/// its text elides instead of running under the buttons (UL-05).
pub fn with_trailing<T, L>(
    ui: &mut Ui,
    align: Align,
    trailing: impl FnOnce(&mut Ui) -> T,
    leading: impl FnOnce(&mut Ui) -> L,
) -> (T, L) {
    ui.with_layout(Layout::right_to_left(align), |ui| {
        let trailing = trailing(ui);
        let leading = ui.with_layout(Layout::left_to_right(align), leading).inner;
        (trailing, leading)
    })
    .inner
}

/// Lines stacked as one block, centred on the height of the horizontal row they sit in, as a mark
/// beside them is (UL-01: `ui.vertical` there takes the row's whole height and starts at its top).
/// The block's height is measured; when it changes the pass is laid out again before it shows.
/// In a vertical layout the lines simply stack.
pub fn centered_lines<R>(ui: &mut Ui, add_lines: impl FnOnce(&mut Ui) -> R) -> R {
    if !ui.layout().is_horizontal() {
        return ui.vertical(add_lines).inner;
    }
    let id = ui.next_auto_id().with("centered lines");
    let known = ui.data(|data| data.get_temp::<f32>(id));
    let slot = ui.available_rect_before_wrap();
    let top = known.map_or(slot.top(), |height| (slot.center().y - height / 2.0).max(slot.top()));
    let block = Rect::from_min_max(pos2(slot.left(), top), slot.max);
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(block).layout(Layout::top_down(Align::Min)));
    let inner = add_lines(&mut child);
    let drawn = child.min_rect();
    ui.advance_cursor_after_rect(drawn);
    let height = drawn.height();
    if known.is_none_or(|known| (known - height).abs() > 0.5) {
        ui.data_mut(|data| data.insert_temp(id, height));
        ui.ctx().request_discard("a centred block of lines was measured");
    }
    inner
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::{Align, Layout, Rect, Sense, UiBuilder, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::centered_lines;

    #[test]
    fn a_block_of_lines_sits_centred_in_its_row() {
        let row = Rc::new(Cell::new(Rect::NOTHING));
        let seen = row.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 120.0))
            .with_context_setup(ui_theme::test_support::install)
            .build_ui(move |ui| {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
                seen.set(rect);
                let mut content = ui.new_child(
                    UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)),
                );
                content.label("Mark");
                centered_lines(&mut content, |ui| {
                    ui.label("Line 0");
                    ui.label("Line 1");
                });
            });
        harness.run();
        let block =
            harness.get_by_label("Line 0").rect().union(harness.get_by_label("Line 1").rect());
        let (top, bottom) = (block.top() - row.get().top(), row.get().bottom() - block.bottom());
        assert!((top - bottom).abs() <= 1.0, "top inset {top}, bottom inset {bottom}");
    }
}
