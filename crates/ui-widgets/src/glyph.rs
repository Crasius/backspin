//! Icons in a layout and as screen readers should meet them. An icon is a drawing
//! ([`ui_theme::theme::icons`]) with no words of its own, so it is either kept out of the
//! accessibility tree or named in words:
//!
//! - [`decorative`]: an icon the text around it already says takes its place in the layout and
//!   stays out of the accessibility tree.
//! - [`named`]: an icon that carries meaning of its own is read as the word it stands for.
//! - [`paint`]: an icon painted centred on a slot, for custom widgets.

use egui::accesskit::Role;
use egui::{Color32, Pos2, Response, Sense, Ui, WidgetInfo, vec2};
use ui_theme::theme::icons::{self, Icon};

/// Paints `icon` `size` square in `color` where a label would sit, without a name for screen
/// readers. The response still takes hover, for a tooltip.
pub fn decorative(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui, icon, rect.center(), size, color);
    }
    response
}

/// [`decorative`], read by screen readers as `name`.
pub fn named(ui: &mut Ui, icon: Icon, size: f32, color: Color32, name: &str) -> Response {
    let response = decorative(ui, icon, size, color);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
    response
}

/// Paints `icon` `size` square in `color`, centred on `center`. The drawings sit centred on
/// their grid, so the slot's centre is the icon's (UL-16).
pub fn paint(ui: &Ui, icon: Icon, center: Pos2, size: f32, color: Color32) {
    icons::paint(ui.painter(), icon, center, size, color);
}
