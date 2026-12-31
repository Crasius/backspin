//! The button that plays a clip ([`play_button`]), for the app's own player and those in views of add-ons.

use egui::accesskit::Role;
use egui::{Color32, Id, Response, Sense, Ui, WidgetInfo, vec2};
use ui_theme::theme::{self, icons, tokens};

/// How the button stands in its bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// A round one in the light inverse fill: the bar's main one.
    Disc,
    /// One like the others beside it.
    Plain,
}

/// The 36 px play button with the filled glyph; `id` is the same while it plays and while it stands, and
/// `name` is what it does now.
pub fn play_button(ui: &mut Ui, id: Id, is_playing: bool, name: &str, look: Look) -> Response {
    let size = vec2(tokens::BAR_CONTROL, tokens::BAR_CONTROL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), name));
    if ui.is_rect_visible(rect) {
        let palette = theme::palette(ui.ctx());
        let (ground, ink, radius) = match look {
            Look::Disc => (palette.inverse, palette.on_inverse, tokens::RADIUS_PILL),
            Look::Plain => (Color32::TRANSPARENT, palette.text_control, tokens::RADIUS_CONTROL),
        };
        let fill = crate::layout::row::state_fill(ui, &response, ground);
        ui.painter().rect_filled(rect, radius, fill);
        let icon = if is_playing { icons::PAUSE } else { icons::PLAY };
        crate::glyph::paint(ui, icon, rect.center(), tokens::ICON_LARGE, ink);
        crate::focus::ring_inside(ui, &response, rect, radius);
    }
    response.on_hover_text(name)
}
