//! The info mark: a small "i" that says in plain words what the thing beside it does. The words
//! show under the pointer, and stay after a click or Enter until the next one, so they are there
//! for a finger and the keyboard too.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::{Popup, Response, RichText, Sense, Ui, WidgetInfo, vec2};
use ui_theme::theme::style::popup_frame;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

/// The side of the mark's target, and the words' widest line. Ours.
pub const TARGET: f32 = 24.0;
const WORDS: f32 = 300.0;

/// The mark for `name`, which `words` explain.
pub fn mark(ui: &mut Ui, name: &str, words: &str) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(TARGET, TARGET), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, t!("info.about", name)));
    let is_lit = response.hovered() || response.has_focus();
    let ink = if is_lit { palette.text_primary } else { palette.text_secondary };
    crate::glyph::paint(ui, icons::INFO, rect.center(), tokens::ICON_SMALL, ink);
    crate::focus::ring_round(ui, &response, rect);
    let say = |ui: &mut Ui| {
        ui.set_max_width(WORDS);
        ui.label(RichText::new(words).font(TypeRole::Body.font()).color(palette.text_primary));
    };
    let frame = popup_frame(&palette).inner_margin(tokens::SPACE_M);
    let shown = Popup::from_toggle_button_response(&response).frame(frame).show(say);
    if shown.is_some() { response } else { response.on_hover_ui(say) }
}
