//! Settings rows and headed sections, drawn as the app's own settings pages draw them: a quiet
//! title, a card, rows with the name at the left and the control at the right, a hint below the
//! name that goes on in the next line when it is long.

use backspin_contract::view::{Kind, Node};
use egui::{Id, Rect, Sense, Ui, UiBuilder, Vec2, vec2};
use ui_theme::theme::tokens;
use ui_widgets::elide;
use ui_widgets::layout::panel;

use crate::painter::Drawer;
use crate::{controls, layout, look};

/// A section's title and the gap below it.
pub(crate) const SECTION_HEAD: f32 = 26.0;
/// The card's edge.
const EDGE: f32 = 1.0;
/// The most of a row its control takes, so that the name keeps its place.
const CONTROL_SHARE: f32 = 0.62;

fn words(node: &Node) -> (&str, Option<&str>) {
    let Kind::Setting { label } = &node.kind else { return ("", None) };
    // Why a setting cannot be used stands where it is seen without looking for it.
    let hint = node.look.disabled_because.as_ref().unwrap_or(&node.look.hint);
    (label, Some(hint.as_str()).filter(|hint| !hint.is_empty()))
}

/// The room the controls of a row take in a row `width` wide.
fn control_size<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): (&'d Node, Id),
    width: f32,
) -> Vec2 {
    let most = (width - 2.0 * panel::ROW_PAD_X) * CONTROL_SHARE;
    let mut size = Vec2::ZERO;
    for (child, id) in layout::children(node, id) {
        let own = layout::wide(d, ui, child, id).min(most);
        let gap = if size.x > 0.0 { tokens::SPACE_M } else { 0.0 };
        size = vec2(size.x + gap + own, size.y.max(layout::high(d, ui, child, id, own)));
    }
    size
}

fn row_height<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, (node, id): (&'d Node, Id), width: f32) -> f32 {
    let controls = control_size(d, ui, (node, id), width);
    panel::setting_height(ui, width, words(node), controls)
}

pub(crate) fn wide<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id) -> f32 {
    let (label, _) = words(node);
    let label = elide::width(ui, label, tokens::TypeRole::Label.font());
    let controls = control_size(d, ui, (node, id), f32::INFINITY).x;
    label.max(tokens::ROW_LABEL_KEEP) + tokens::SPACE_M + controls + 2.0 * panel::ROW_PAD_X
}

/// The height of the card of `rows` at `width`.
pub(crate) fn high<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    rows: &[(&'d Node, Id)],
    width: f32,
) -> f32 {
    let inner = width - 2.0 * EDGE;
    rows.iter().map(|row| row_height(d, ui, *row, inner)).sum::<f32>() + 2.0 * EDGE
}

/// The card of `rows` in `rect`.
pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, rows: &[(&'d Node, Id)], rect: Rect) {
    let Some((_, first)) = rows.first() else { return };
    let builder = UiBuilder::new().scope_id(first.with("settings card")).max_rect(rect);
    let mut ui = ui.new_child(builder);
    panel::card(&mut ui, None, |ui, card| {
        for (node, id) in rows {
            let height = row_height(d, ui, (node, *id), ui.available_width());
            let was = d.setting.replace(words(node).0);
            card.setting_of(ui, (height, false), words(node), |ui| {
                if node.look.disabled_because.is_some() {
                    ui.disable();
                }
                for (child, id) in layout::children(node, *id).rev() {
                    control(d, ui, child, id);
                }
            });
            d.setting = was;
        }
    });
}

/// A row's control at the cursor, from the right end leftwards; several in a row keep their order.
fn control<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id) {
    let is_line = matches!(node.kind, Kind::Row) && node.look.width.is_none();
    if is_line && !controls::takes_click(node) {
        for (child, id) in layout::children(node, id).rev() {
            control(d, ui, child, id);
        }
        return;
    }
    if controls::is_control(node) && node.look.width.is_none() {
        ui.push_id(id, |ui| {
            if node.look.disabled_because.is_some() {
                ui.disable();
            }
            controls::draw(d, ui, node, id);
        });
        return;
    }
    let width = layout::wide(d, ui, node, id).min(ui.available_width() * CONTROL_SHARE);
    let height = layout::high(d, ui, node, id, width);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    layout::draw(d, ui, node, id, rect);
}

/// A section's title with its tools at the end.
pub(crate) fn section_head<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    (title, node): (&str, &'d Node),
    id: Id,
    rect: Rect,
) {
    // Over a card the title stands a little in from its edge; over anything else it stands on it.
    let is_over_card = node
        .children
        .iter()
        .find(|child| child.kind != Kind::Nothing)
        .is_some_and(|first| matches!(first.kind, Kind::Setting { .. } | Kind::Card));
    let inset = if is_over_card { 0.0 } else { panel::GROUP_INSET };
    let words = rect.with_min_x(rect.left() - inset);
    ui_widgets::within(ui, words, |ui| panel::group_title(ui, title));
    let mut right = rect.right();
    let middle = rect.top() + (rect.height() - tokens::SPACE_S) / 2.0;
    for (at, tool) in node.tools.iter().enumerate().rev() {
        let id = id.with(("tool", at));
        let width = layout::wide(d, ui, tool, id);
        let height = layout::high(d, ui, tool, id, width);
        let place = egui::pos2(right - width, middle - height / 2.0);
        layout::draw(d, ui, tool, id, Rect::from_min_size(place, vec2(width, height)));
        right -= width + look::gap(node).min(tokens::SPACE_S);
    }
}
