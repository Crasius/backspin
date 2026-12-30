//! Settings rows, drawn as the app's own settings pages draw them: a card, rows with the name at the
//! left and the control at the right, a hint below the name that goes on in the next line when it is
//! long.

use backspin_contract::view::{Kind, Node};
use bsp_view::{Id, children, is_control, takes_click};
use egui::{Rect, Sense, Ui, UiBuilder, Vec2, vec2};
use ui_theme::theme::tokens;
use ui_widgets::elide;
use ui_widgets::layout::panel;

use crate::controls;
use crate::nodes::card;
use crate::painter::Drawer;
use crate::stage::{area, eid};

/// The card's edge: its line and the point inside it (`panel::card`).
const EDGE: f32 = 2.0;
/// The part of a row its controls may always take. They take more where a short name leaves it.
const CONTROL_SHARE: f32 = 0.62;

fn words(node: &Node) -> (&str, Option<&str>) {
    let Kind::Setting { label } = &node.kind else { return ("", None) };
    // Why a setting cannot be used stands where it is seen without looking for it.
    let hint = node.look.disabled_because.as_ref().unwrap_or(&node.look.hint);
    (label, Some(hint.as_str()).filter(|hint| !hint.is_empty()))
}

/// The most a control of `node`'s row takes in a row with `inner` between its pads.
fn most(ui: &Ui, node: &Node, inner: f32) -> f32 {
    let name = elide::width(ui, words(node).0, tokens::TypeRole::Label.font()).ceil();
    (inner * CONTROL_SHARE).max(inner - name - tokens::SPACE_M)
}

/// The room the controls of a row take in a row `width` wide.
fn control_size<'d>(
    d: &mut Drawer<'d, '_>,
    ui: &Ui,
    (node, id): (&'d Node, Id),
    width: f32,
) -> Vec2 {
    let most = most(ui, node, width - 2.0 * panel::ROW_PAD_X);
    let mut size = Vec2::ZERO;
    for (child, id) in children(node, id) {
        let own = d.wide(ui, child, id).min(most);
        let gap = if size.x > 0.0 { tokens::SPACE_M } else { 0.0 };
        size = vec2(size.x + gap + own, size.y.max(d.high(ui, child, id, own)));
    }
    size
}

fn row_height<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, (node, id): (&'d Node, Id), width: f32) -> f32 {
    match node.kind {
        Kind::Setting { .. } if node.look.is_one_line => tokens::SETTINGS_ROW,
        Kind::Setting { .. } => {
            let controls = control_size(d, ui, (node, id), width);
            panel::setting_height(ui, width, words(node), controls)
        }
        _ => card::high(ui, node, width),
    }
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
    lead(rows) + rows.iter().map(|row| row_height(d, ui, *row, inner)).sum::<f32>() + 2.0 * EDGE
}

/// The room above the first row: a bar has none of its own, as it follows what it belongs to.
fn lead(rows: &[(&Node, Id)]) -> f32 {
    let is_bar =
        |node: &Node| matches!(node.kind, Kind::Meter { .. } | Kind::Level(_) | Kind::Progress(_));
    if rows.first().is_some_and(|(node, _)| is_bar(node)) { tokens::SPACE_M } else { 0.0 }
}

/// The card of `rows` in `rect`: settings, and what stands between them ([`card`]).
pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, rows: &[(&'d Node, Id)], rect: Rect) {
    let Some((_, first)) = rows.first() else { return };
    let builder = UiBuilder::new().scope_id(eid(first.with("settings card"))).max_rect(rect);
    let mut ui = ui.new_child(builder);
    panel::card(&mut ui, None, |ui, card| {
        ui.add_space(lead(rows));
        for (node, id) in rows {
            if !matches!(node.kind, Kind::Setting { .. }) {
                card::draw(d, ui, card, node, *id);
                continue;
            }
            let width = ui.available_width();
            let height = row_height(d, ui, (node, *id), width);
            let most = most(ui, node, width - 2.0 * panel::ROW_PAD_X);
            let was = d.stage.setting.replace(words(node).0);
            let controls = |ui: &mut Ui| {
                if node.look.disabled_because.is_some() {
                    ui.disable();
                }
                for (child, id) in children(node, *id).rev() {
                    control(d, ui, (child, id), most);
                }
            };
            if node.look.is_one_line {
                card.setting(ui, words(node), controls);
            } else {
                card.setting_of(ui, (height, false), words(node), controls);
            }
            d.stage.setting = was;
        }
    });
}

/// A row's control at the cursor, from the right end leftwards and `most` wide; several in a row
/// keep their order.
fn control<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, (node, id): (&'d Node, Id), most: f32) {
    let is_line = matches!(node.kind, Kind::Row) && node.look.width.is_none();
    if is_line && !takes_click(node) {
        for (child, id) in children(node, id).rev() {
            control(d, ui, (child, id), most);
        }
        return;
    }
    if is_control(node) && node.look.width.is_none() {
        ui.push_id(eid(id), |ui| {
            if node.look.disabled_because.is_some() {
                ui.disable();
            }
            controls::draw(d, ui, node, id);
        });
        return;
    }
    let width = d.wide(ui, node, id).min(most).min(ui.available_width());
    let height = d.high(ui, node, id, width);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    d.draw(ui, node, id, area(rect));
}
