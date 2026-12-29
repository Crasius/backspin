//! What is dragged onto a view, and what an add-on's own nodes carry.
//!
//! Who takes what and where on it is the core's to say ([`bsp_view::Carried`]). Here egui holds what
//! is carried, and what comes of a drop is shown ([`land`], once per view).

use std::sync::Arc;

use backspin_contract::view::Look;
use bsp_view::{Carried, Landing, Mark};
use egui::{
    Align2, Area, Context, DragAndDrop, Id, Order, Pos2, Response, Sense, Stroke, StrokeKind, Ui,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, style};

use crate::painter::{Drawer, Hand};
use crate::stage::{at, lifted, rect};

/// Starts dragging `own`: from now on every view shows what it takes of it. The wall calls it too,
/// for its clips.
pub fn carry(ctx: &Context, own: Carried) {
    DragAndDrop::set_payload(ctx, own);
}

/// A node that can be dragged: the hand takes it when it is pulled away.
pub(crate) fn drags(hand: &Hand<'_, '_>, response: &Response, look: &Look) {
    if response.drag_started()
        && let Some(own) = Carried::by(&hand.added.addon, look)
    {
        lifted::begins(&response.ctx, response.rect);
        carry(&response.ctx, own);
    }
}

/// Marks the node a drop would go to, says under the pointer what it does, and does it when the
/// pointer lets go.
pub(crate) fn land(d: &mut Drawer<'_, '_>, ui: &Ui) {
    if !DragAndDrop::has_payload_of_type::<Carried>(ui.ctx()) {
        return;
    }
    // With Shift clips leave what the wall shows, where that means something.
    let from = ui
        .input(|input| input.modifiers.shift)
        .then(|| d.stage.painter.parts.on_wall(&d.stage.added.addon))
        .flatten();
    let is_let_go = ui.input(|input| input.pointer.any_released());
    let Some(landing) = d.lands(ui, from, is_let_go) else { return };
    let Some(pointer) = ui.ctx().pointer_hover_pos() else { return };
    let palette = d.stage.palette;
    let line = Stroke::new(tokens::RING_WIDTH, palette.accent);
    match landing.mark {
        Mark::Around(own) => {
            let radius = tokens::RADIUS_SMALL;
            ui.painter().rect_stroke(rect(own), radius, line, StrokeKind::Inside);
        }
        Mark::Line { from, to } => {
            ui.painter().line_segment([at(from), at(to)], line);
        }
        Mark::Open => {}
    }
    hint(ui, pointer, &landing, &palette);
    if is_let_go {
        let _: Option<Arc<Carried>> = DragAndDrop::take_payload(ui.ctx());
    }
}

/// The line under the pointer that says what a drop does, or why not.
fn hint(ui: &Ui, pointer: Pos2, own: &Landing, palette: &Palette) {
    let ink = if own.is_refused { palette.error } else { palette.text_primary };
    let words = own.says.as_str();
    if words.is_empty() {
        return;
    }
    Area::new(Id::unique("ui-view drop hint"))
        .order(Order::Tooltip)
        .fixed_pos(pointer + vec2(tokens::SPACE_L, tokens::SPACE_M))
        .pivot(Align2::LEFT_TOP)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            style::words_frame(palette).show(ui, |ui| {
                let galley = text::line(ui, words, TypeRole::Body.font(), ink, 320.0);
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter().galley(rect.min, galley, ink);
            });
        });
}
