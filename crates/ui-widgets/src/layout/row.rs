//! Rows: the plates of custom-painted clickable rows and cards (eased hover, an immediate pressed
//! tint, an animated selection).

use egui::{Color32, Rect, Response, Ui, pos2, vec2};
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
