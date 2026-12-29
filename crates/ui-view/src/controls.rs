//! What a user can do something with: the controls, and any other node that takes a click.

use backspin_contract::view::{Kind, Node, On, Value, Weight};
use egui::accesskit::Role;
use egui::{Color32, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo};
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::row;

use crate::look;
use crate::painter::Drawer;

/// The app's button for a node, `None` when it is none.
fn button(node: &Node) -> Option<Button<'_>> {
    let Kind::Button { label, icon, weight, is_busy } = &node.kind else { return None };
    let icon = icon.as_ref().map(look::icon);
    let button = match (icon, label.as_str()) {
        (Some(icon), "") => Button::icon_small(icon, &node.look.hint),
        (icon, label) => {
            let button = match weight {
                Weight::Normal => Button::secondary(label).outlined(),
                Weight::Primary => Button::primary(label),
                Weight::Quiet => Button::subtle(label),
                Weight::Danger => Button::danger(label),
            };
            if let Some(icon) = icon { button.with_icon(icon) } else { button }
        }
    };
    Some(if *is_busy { button.busy(true) } else { button })
}

pub(crate) fn wide(_: &Drawer<'_, '_>, ui: &Ui, node: &Node) -> f32 {
    button(node).map_or(0.0, |button| button.width(ui))
}

pub(crate) fn draw(d: &mut Drawer<'_, '_>, ui: &mut Ui, node: &Node) {
    let Some(button) = button(node) else { return };
    let width = ui.available_width();
    let mut response = button.min_width(width).show(ui);
    if response.clicked() {
        clicked(d, node);
    }
    if let Some(because) = &node.look.disabled_because {
        response = response.on_disabled_hover_text(because);
    }
    let has_words = matches!(&node.kind, Kind::Button { label, .. } if !label.is_empty());
    if has_words && !node.look.hint.is_empty() {
        response.on_hover_text(&node.look.hint);
    }
}

/// What a click on any node does.
fn clicked(d: &mut Drawer<'_, '_>, node: &Node) {
    if let Some(shows) = &node.look.shows {
        d.painter.parts.show_on_wall(shows);
    }
    d.act(node, On::Click, Value::None);
}

/// Whether a node that is no control of its own is one here: a card or a row that can be clicked.
pub(crate) fn is_surface(node: &Node) -> bool {
    let is_control = matches!(node.kind, Kind::Button { .. } | Kind::Item { .. });
    !is_control && (node.action(On::Click).is_some() || node.look.shows.is_some())
}

/// What lies under a node: a card's surface, the plate of what can be clicked. Its response when it
/// can be.
pub(crate) fn surface(
    d: &mut Drawer<'_, '_>,
    ui: &Ui,
    node: &Node,
    id: Id,
    rect: Rect,
) -> Option<Response> {
    let is_card = matches!(node.kind, Kind::Card);
    let radius = if is_card { tokens::RADIUS_MEDIUM } else { tokens::RADIUS_CONTROL };
    let response = is_surface(node).then(|| {
        let response = ui.interact(rect, id.with("surface"), Sense::click());
        let name = node.words().join(", ");
        response.widget_info(|| {
            let is_on = node.look.is_selected;
            WidgetInfo::selected(Role::Button, response.enabled(), is_on, &name)
        });
        if response.clicked() {
            clicked(d, node);
        }
        response
    });
    let palette = &d.palette;
    let rest = match (is_card, node.look.is_selected) {
        (true, _) => palette.panel,
        (false, true) => palette.raise,
        (false, false) => Color32::TRANSPARENT,
    };
    let fill = response.as_ref().map_or(rest, |response| row::state_fill(ui, response, rest));
    let edge = match (is_card, node.look.is_selected) {
        (true, true) => Stroke::new(tokens::RING_WIDTH, palette.inverse),
        (true, false) => Stroke::new(1.0, palette.line),
        (false, _) => Stroke::NONE,
    };
    if fill != Color32::TRANSPARENT || edge != Stroke::NONE {
        ui.painter().rect(rect, radius, fill, edge, StrokeKind::Inside);
    }
    response
}
