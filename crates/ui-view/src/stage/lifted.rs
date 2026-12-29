//! What the hand carries, as a picture under the pointer.
//!
//! A node that is dragged is drawn once more, where the pointer is: its finished shapes are kept
//! from the first frame it is carried in, so it stays in the hand while its place scrolls away, and
//! its add-on is asked nothing. One that says what is in the hand in place of it has that drawn
//! there (`.drags_as(..)`). Where it stands it fades, unless it says itself how it looks there
//! (`.when(Dragged, ..)`).
//!
//! **Bound**: the shapes of the nodes that go together, for as long as they are carried.

use std::sync::Arc;

use backspin_contract::view::{Look, State};
use bsp_view::Carried;
use egui::emath::TSTransform;
use egui::epaint::shape_transform::adjust_colors;
use egui::epaint::{ClippedShape, Shape};
use egui::layers::{PaintList, ShapeIdx};
use egui::{Align2, Context, DragAndDrop, Id, LayerId, Order, Rect, Ui, UiBuilder, Vec2, vec2};
use ui_theme::theme::tokens::{self, TypeRole};

use crate::painter::Drawer;
use crate::stage::area;

/// How much of it is left where it stood.
const LEFT: f32 = 0.35;
/// How much of what is under it shows through it in the hand.
const HELD: f32 = 0.92;
/// The widest that is drawn there in place of it.
const WIDEST: f32 = 360.0;
/// How far a shade reaches out of it.
const SHADE: f32 = 24.0;

/// What is in the hand.
#[derive(Clone)]
struct Lifted {
    /// From its own top left corner.
    shapes: Arc<[ClippedShape]>,
    size: Vec2,
    /// The frame it was last drawn in: the views of one frame share it.
    drawn: u64,
}

fn lifted_id() -> Id {
    Id::unique("ui-view what is in the hand")
}

fn grab_id() -> Id {
    Id::unique("ui-view where the hand took it")
}

/// The hand takes what stands in `rect`.
pub(crate) fn begins(ctx: &Context, rect: Rect) {
    let from = ctx.input(|input| input.pointer.press_origin());
    let grab = from.map_or(Vec2::ZERO, |from| from - rect.min);
    ctx.data_mut(|data| {
        data.insert_temp(grab_id(), grab);
        data.remove::<Lifted>(lifted_id());
    });
    ctx.request_repaint();
}

/// Draws a node that is carried in `rect`: `then` draws it as it is.
pub(crate) fn draw(ui: &mut Ui, rect: Rect, look: &Look, then: impl FnOnce(&mut Ui)) {
    let layer = ui.layer_id();
    let count = |ui: &Ui| ui.ctx().graphics(|all| all.get(layer).map_or(0, |own| own.next_idx().0));
    let first = count(ui);
    then(ui);
    let last = count(ui);
    let is_new = ui.data(|data| data.get_temp::<Lifted>(lifted_id()).is_none());
    // Of several that go together the one the hand took is seen.
    let is_taken =
        ui.input(|input| input.pointer.press_origin()).is_some_and(|from| rect.contains(from));
    if is_new && is_taken {
        let home = TSTransform::from_translation(-rect.min.to_vec2());
        let seen = rect.expand(SHADE);
        let shapes = ui.ctx().graphics(|all| {
            let own = all.get(layer).into_iter().flat_map(PaintList::all_entries);
            let own = own.skip(first).take(last - first).cloned().map(|mut own| {
                own.clip_rect = own.clip_rect.intersect(seen);
                own.transform(home);
                own
            });
            own.collect()
        });
        let own = Lifted { shapes, size: rect.size(), drawn: 0 };
        ui.data_mut(|data| data.insert_temp(lifted_id(), own));
    }
    let says = look.when.iter().any(|own| own.on.asks(State::Dragged));
    if says {
        return;
    }
    ui.ctx().graphics_mut(|all| {
        let shapes = all.entry(layer);
        for at in first..last {
            shapes.mutate_shape(ShapeIdx(at), |own| fade(&mut own.shape));
        }
    });
}

fn fade(own: &mut Shape) {
    adjust_colors(own, |color| *color = color.gamma_multiply(LEFT));
}

/// Draws what is in the hand where the pointer is, once in a frame, and forgets it when the hand
/// let go.
pub(crate) fn follows(d: &mut Drawer<'_, '_>, ui: &Ui) {
    let ctx = ui.ctx();
    let Some(mut own) = ctx.data(|data| data.get_temp::<Lifted>(lifted_id())) else { return };
    let carried = DragAndDrop::payload::<Carried>(ctx);
    let Some(Carried::Item { others, .. }) = carried.as_deref() else {
        ctx.data_mut(|data| data.remove::<Lifted>(lifted_id()));
        return;
    };
    let frame = ctx.cumulative_frame_nr();
    let Some(hand) = ctx.pointer_latest_pos().filter(|_| own.drawn != frame) else { return };
    let grab = ctx.data(|data| data.get_temp::<Vec2>(grab_id())).unwrap_or_default();
    // Under the words about the drop, over everything else.
    let layer = LayerId::new(Order::Foreground, lifted_id());
    let place = if let Some((node, id)) = d.in_hand() {
        let width = d.wide(ui, node, id).min(WIDEST);
        let size = vec2(width, d.high(ui, node, id, width));
        // The hand has it where it had the whole of it.
        let place = Rect::from_min_size(hand - grab * size / own.size.max(Vec2::splat(1.0)), size);
        let builder = UiBuilder::new().layer_id(layer).max_rect(place);
        let mut ui = Ui::new(ctx.clone(), lifted_id(), builder);
        ui.multiply_opacity(HELD);
        d.draw(&mut ui, node, id, area(place));
        place
    } else {
        let mut painter = ctx.layer_painter(layer);
        painter.set_opacity(HELD);
        let corner = hand - grab;
        let there = TSTransform::from_translation(corner.to_vec2());
        for shape in own.shapes.iter() {
            let mut shape = shape.clone();
            shape.transform(there);
            painter.with_clip_rect(shape.clip_rect).add(shape.shape);
        }
        Rect::from_min_size(corner, own.size)
    };
    if !others.is_empty() {
        let (painter, palette) = (ctx.layer_painter(layer), d.stage.palette);
        painter.circle_filled(place.right_top(), tokens::SPACE_M, palette.accent);
        let (font, count) = (TypeRole::Small.font(), others.len() + 1);
        let middle = Align2::CENTER_CENTER;
        painter.text(place.right_top(), middle, count, font, palette.on_accent);
    }
    own.drawn = frame;
    ctx.data_mut(|data| data.insert_temp(lifted_id(), own));
}
