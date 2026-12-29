//! What opens over a node of a view ([`bsp_view::Floating`]), as the app's own popovers and
//! tooltips stand.

use bsp_view::Floating;
use egui::{Area, Key, Modifiers, Order, Sense, Ui};
use ui_theme::pointer;
use ui_theme::theme::{Palette, motion, style};

use crate::stage::{eid, rect};

/// Calls `then` once with a layer over all others.
pub(crate) fn show(ui: &Ui, palette: &Palette, own: Floating, then: impl FnOnce(&mut Ui)) {
    let (ctx, id, place) = (ui.ctx(), eid(own.id), rect(own.rect));
    let order = if own.takes_hands { Order::Foreground } else { Order::Tooltip };
    let area = Area::new(id).order(order).fixed_pos(place.min).constrain(false);
    area.interactable(own.takes_hands).show(ctx, |ui| {
        ui.multiply_opacity(motion::progress(ctx, id.with("reveal"), true, motion::REVEAL));
        ui.allocate_exact_size(place.size(), Sense::hover());
        if !own.is_bare {
            ui.painter().add(style::popup_shape(palette, place));
        }
        ui_widgets::within(ui, place, |ui| {
            ui.shrink_clip_rect(place);
            then(ui);
        });
    });
}

/// Whether the user closes it: Escape, or a press beside it and what it belongs to.
pub(crate) fn closes(ui: &Ui, own: Floating) -> bool {
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
        || pointer::closes_popup(ui.ctx(), rect(own.rect), Some(rect(own.anchor)))
}
