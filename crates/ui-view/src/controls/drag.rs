//! What is dragged onto a view, and what an add-on's own nodes carry.
//!
//! Who takes what and where on it is the core's to say ([`bsp_view::Carried`]). Here egui holds what
//! is carried and shows what comes of a drop. Nodes lie in each other; the innermost one that takes
//! what is dragged gets it ([`offer`], [`land`] once per view).

use std::sync::Arc;

use backspin_contract::view::{Look, On, Reaction, Value};
use bsp_view::{Carried, Dropping, Landing, Mark, Pos, Stage as _, Target, Use};
use egui::{
    Align2, Area, Context, DragAndDrop, Id, Order, Pos2, Response, Sense, Stroke, StrokeKind, Ui,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, style};

use crate::painter::{Drawer, Hand};
use crate::stage::{area, at, lifted, rect};

/// Starts dragging `own`: from now on every view shows what it takes of it. The wall calls it too,
/// for its clips.
pub fn carry(ctx: &Context, own: Carried) {
    DragAndDrop::set_payload(ctx, own);
}

/// The node a drop would go to.
pub(crate) struct Over<'d> {
    target: Target<'d>,
    on: &'d [Reaction],
    id: Id,
}

/// Whether a node that looks like this is in the hand, by itself or with others.
pub(crate) fn is_carried(ctx: &Context, addon: &str, look: &Look) -> bool {
    let Some(item) = &look.drags else { return false };
    DragAndDrop::payload::<Carried>(ctx).is_some_and(|own| own.holds(addon, item))
}

/// A node that can be dragged; whether it is in the hand now.
pub(crate) fn drags(hand: &Hand<'_, '_>, response: &Response, look: &Look) -> bool {
    let addon = &hand.added.addon;
    if response.drag_started()
        && let Some(own) = Carried::by(addon, look)
    {
        lifted::begins(&response.ctx, response.rect);
        carry(&response.ctx, own);
    }
    is_carried(&response.ctx, addon, look)
}

/// Which node a drop goes to, for the frame after: only when a view is drawn is it known.
#[derive(Clone, Copy, PartialEq)]
struct Goes {
    to: Id,
    is_refused: bool,
}

fn goes_id() -> Id {
    Id::unique("ui-view drop goes to")
}

/// Offers what takes something as the place of a drop, when it takes what is dragged and the pointer
/// is on it. What it is to what is dragged, as the last frame found it.
pub(crate) fn offer<'d>(
    hand: &mut Hand<'d, '_>,
    ui: &Ui,
    (look, on): (&'d Look, &'d [Reaction]),
    response: &Response,
) -> Dropping {
    let id = response.id;
    let Some(takes) = &look.takes else { return Dropping::None };
    let Some(carried) = DragAndDrop::payload::<Carried>(ui.ctx()) else { return Dropping::None };
    let target = Target { takes, rect: area(response.rect), beside: hand.beside };
    let is_over = || ui.rect_contains_pointer(rect(target.reach()));
    match carried.is_for(&hand.added.addon, look) {
        Use::None => return Dropping::None,
        Use::Itself => {
            if is_over() {
                hand.target = None;
            }
            return Dropping::None;
        }
        Use::Takes if is_over() => hand.target = Some(Over { target, on, id }),
        Use::Takes => {}
    }
    match ui.data(|data| data.get_temp::<Goes>(goes_id())) {
        Some(own) if own.to == id && own.is_refused => Dropping::Refused,
        Some(own) if own.to == id => Dropping::Over,
        _ => Dropping::Can,
    }
}

/// Marks the node a drop would go to, says under the pointer what it does, and does it when the
/// pointer lets go.
pub(crate) fn land(d: &mut Drawer<'_, '_>, ui: &Ui) {
    let Some(Over { target, on, id }) = d.stage.target.take() else { return };
    let Some(carried) = DragAndDrop::payload::<Carried>(ui.ctx()) else { return };
    let Some(pointer) = ui.ctx().pointer_hover_pos() else { return };
    // With Shift clips leave what the wall shows, where that means something.
    let from = ui
        .input(|input| input.modifiers.shift)
        .then(|| d.stage.painter.parts.on_wall(&d.stage.added.addon))
        .flatten();
    let landing = carried.lands(&target, Pos::new(pointer.x, pointer.y), from);
    let goes = Goes { to: id, is_refused: landing.is_refused };
    let is_new = ui.data_mut(|data| {
        let before = data.get_temp::<Goes>(goes_id());
        data.insert_temp(goes_id(), goes);
        before != Some(goes)
    });
    if is_new {
        ui.ctx().request_repaint();
    }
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
    }
    hint(ui, pointer, &landing, &palette);
    if ui.input(|input| input.pointer.any_released()) {
        let _: Option<Arc<Carried>> = DragAndDrop::take_payload(ui.ctx());
        // One that is refused is told as well: what refused it says so aloud.
        let own = on.iter().find(|own| own.on == On::Drop);
        if let Some(own) = own {
            d.stage.send(own.action, Value::Drop(landing.drop), false);
        }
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
            style::popup_frame(palette).show(ui, |ui| {
                let galley = text::line(ui, words, TypeRole::Body.font(), ink, 320.0);
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter().galley(rect.min, galley, ink);
            });
        });
}
