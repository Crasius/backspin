//! A room of a view that scrolls ([`bsp_view::Scrolled`]).

use backspin_contract::view::Axis;
use bsp_view::Scrolled;
use egui::scroll_area::State;
use egui::{Id, Rect, ScrollArea, Sense, Ui, vec2};
use ui_theme::theme::{motion, tokens};

/// How much of the way to where it rests is gone after a frame, and how near is there.
const STEP: f32 = 0.3;
const THERE: f32 = 0.5;

/// Scrolls in `ui`, whose room and id are the node's: `long` says how long all of it is in the room
/// that is left beside the bar, and `draw` draws it.
pub(crate) fn show(
    ui: &mut Ui,
    own: Scrolled<'_>,
    long: impl FnOnce(&mut Ui, f32) -> f32,
    draw: impl FnOnce(&mut Ui, Rect),
) {
    let is_across = own.how.way == Axis::Across;
    let area = if is_across { ScrollArea::horizontal() } else { ScrollArea::vertical() };
    let mut area = area.id_salt("scroll").auto_shrink(false);
    if own.how.follows_end {
        area = if is_across { area.stick_to_right(true) } else { area.stick_to_bottom(true) };
    }
    let id = ui.make_persistent_id("scroll");
    if let Some(at) = rests(ui, id, &own, is_across) {
        area = if is_across {
            area.horizontal_scroll_offset(at)
        } else {
            area.vertical_scroll_offset(at)
        };
    }
    area.show(ui, |ui| {
        let size = if is_across {
            let height = ui.available_height();
            vec2(long(ui, height), height)
        } else {
            let width = (ui.available_width() - tokens::SCROLL_GUTTER).max(0.0);
            vec2(width, long(ui, width))
        };
        let (place, _) = ui.allocate_exact_size(size, Sense::hover());
        draw(ui, place);
    });
}

/// Where the next step to a place it rests at takes it, while nobody scrolls it.
fn rests(ui: &Ui, id: Id, own: &Scrolled<'_>, is_across: bool) -> Option<f32> {
    let ctx = ui.ctx();
    let state = State::load(ctx, id)?;
    let axis = usize::from(!is_across);
    let now = state.clamped_offset()[axis];
    let nearest = own
        .stops
        .iter()
        .copied()
        .min_by(|one, two| (one - now).abs().total_cmp(&(two - now).abs()))?;
    let is_moved =
        ui.input(|input| input.smooth_scroll_delta != egui::Vec2::ZERO || input.pointer.any_down());
    // The last one may lie further than it scrolls.
    let last = ui.data(|data| data.get_temp::<f32>(id)).filter(|_| !is_moved);
    let is_stuck = last.is_some_and(|last| last.to_bits() == now.to_bits());
    if is_moved || (nearest - now).abs() < THERE || is_stuck {
        ui.data_mut(|data| data.remove::<f32>(id));
        return None;
    }
    ui.data_mut(|data| data.insert_temp(id, now));
    ctx.request_repaint();
    let step = if motion::is_on(ctx) { STEP } else { 1.0 };
    let next = now + (nearest - now) * step;
    Some(if (nearest - next).abs() < THERE { nearest } else { next })
}
