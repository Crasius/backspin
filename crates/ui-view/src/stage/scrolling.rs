//! A room of a view that scrolls ([`bsp_view::Scrolled`]).

use backspin_contract::view::Axis;
use bsp_view::Scrolled;
use egui::scroll_area::State;
use egui::{AsIdSalt, DragAndDrop, Id, IdSalt, Rect, ScrollArea, Sense, Ui, vec2};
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
    let id = known(ui, "scroll");
    if let Some(at) = rests(ui, id, &own, is_across) {
        area = if is_across {
            area.horizontal_scroll_offset(at)
        } else {
            area.vertical_scroll_offset(at)
        };
    }
    show_carried(area, ui, (id, is_across), |ui| {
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

/// The id egui has for a scroll area with this salt: it makes one of the salt's own hash.
pub(crate) fn known(ui: &Ui, salt: impl AsIdSalt) -> Id {
    ui.make_persistent_id(IdSalt::new(salt))
}

/// The longest frame it goes on for as if it had lasted that long, in seconds.
const LONGEST: f32 = 0.1;

/// Shows `area`, which egui knows as `id`, a little further while something is carried near its edge
/// ([`bsp_view::scrolls_at`]), and goes on until it is at its end.
pub(crate) fn show_carried(
    area: ScrollArea,
    ui: &mut Ui,
    (id, is_across): (Id, bool),
    draw: impl FnOnce(&mut Ui),
) {
    let Some((from, by)) = carried(ui, id, is_across) else {
        area.show(ui, draw);
        return;
    };
    let to = (from + by).max(0.0);
    let area =
        if is_across { area.horizontal_scroll_offset(to) } else { area.vertical_scroll_offset(to) };
    let now = area.show(ui, draw).state.clamped_offset()[usize::from(!is_across)];
    if now.to_bits() != from.to_bits() {
        ui.ctx().request_repaint();
    }
}

/// Where such a room is scrolled to, and how much further it goes in this frame.
fn carried(ui: &Ui, id: Id, is_across: bool) -> Option<(f32, f32)> {
    let ctx = ui.ctx();
    let room = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    if !DragAndDrop::has_any_payload(ctx) || !ui.rect_contains_pointer(room) {
        return None;
    }
    let at = ctx.pointer_hover_pos()?;
    let (at, ends) = if is_across {
        (at.x, (room.left(), room.right()))
    } else {
        (at.y, (room.top(), room.bottom()))
    };
    let by = bsp_view::scrolls_at(at, ends) * ui.input(|input| input.stable_dt).min(LONGEST);
    let now = State::load(ctx, id).filter(|_| by != 0.0)?.clamped_offset();
    Some((now[usize::from(!is_across)], by))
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
    let is_wheeled = ui.input(|input| input.smooth_scroll_delta != egui::Vec2::ZERO);
    if is_wheeled {
        // With the wheel at rest there may be no other frame to find where it is.
        ctx.request_repaint();
    }
    let is_moved = is_wheeled || ui.input(|input| input.pointer.any_down());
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
