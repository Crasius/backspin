//! The lines a user sorts by ([`Kind::Shelf`]) in the list beside the wall: the app's own line for
//! everything there is ([`Everything`]), a line that parts it from them, then the add-on's. The
//! arrows walk them all.
//!
//! [`Kind::Shelf`]: backspin_contract::view::Kind::Shelf

use backspin_contract::view::{Kind, Node};
use bsp_view::{Id, children};
use egui::accesskit::Role;
use egui::{Rect, Sense, Stroke, Ui, WidgetInfo, pos2};
use ui_theme::theme::tokens;

use super::items::{self, ROW, Row};
use crate::painter::Drawer;
use crate::stage::area;

/// Between the app's line and the first of the add-on's, with the line that parts them.
const PARTED: f32 = 15.0;
const LINE_Y: f32 = 7.5;
/// Where the words of the app's line start: over the marks of the others.
const WORDS_X: f32 = 26.0;

pub(crate) fn high<'d>(d: &mut Drawer<'d, '_>, ui: &Ui, node: &'d Node, id: Id, width: f32) -> f32 {
    let own = if d.stage.painter.parts.everything().is_some() { ROW + PARTED } else { 0.0 };
    own + d.stacked(ui, node, id, width)
}

pub(crate) fn draw<'d>(d: &mut Drawer<'d, '_>, ui: &mut Ui, node: &'d Node, id: Id, rect: Rect) {
    let mut top = rect.top();
    if let Some(all) = d.stage.painter.parts.everything() {
        let row = Rect::from_min_size(rect.min, egui::vec2(rect.width(), ROW));
        let line = id.with("everything");
        let response = ui.interact(row, items::focus_id(line), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::TreeItem, response.enabled(), all.is_shown, &all.name)
        });
        let look = Row { label: &all.label, trailing: &all.count, is_selected: all.is_shown };
        items::plain_row(d, ui, &response, &look, WORDS_X);
        if all.takes_focus {
            response.request_focus();
            response.scroll_to_me(None);
        }
        d.stage.lines.push(items::Line::everything(line));
        if response.clicked() {
            d.stage.painter.parts.show_everything();
        }
        // Without a line under it, it parts nothing.
        if children(node, id).next().is_some() {
            let y = row.bottom() + LINE_Y;
            let x = rect.left() + tokens::SPACE_S..=rect.right() - tokens::SPACE_S;
            ui.painter().hline(x, y, Stroke::new(1.0, d.stage.palette.line));
        }
        top = row.bottom() + PARTED;
    }
    if let Kind::Shelf { naming, .. } = &node.kind {
        d.stage.naming = Some(naming.as_str()).filter(|own| !own.is_empty());
    }
    d.column(ui, node, id, area(Rect::from_min_max(pos2(rect.left(), top), rect.max)));
    d.stage.naming = None;
}
