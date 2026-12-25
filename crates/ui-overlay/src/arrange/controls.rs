//! The rows inside the keys (module doc of `super`, The rows): the picked cap's section, which
//! stands on top of the inspector's ([`cap_rows`]: its label, "Keys wide", "Keys high", "Hide
//! key" and "Reset key"), and "Reset all keys" ([`reset_all`]) beside the key picker.

use bsp_i18n::{Text, decimal, t, text};
use bsp_model::clip::overlay::{CapCell, CapKey};
use egui::{Ui, vec2};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field;

use super::grid::sized_to;
use super::{FIELD, place, reset, reshow, toggle};
use crate::panel;
use crate::{Ctx, Target};

/// The rows of a cap's size: the unit stands in the name, so the value's narrow column holds
/// only the number and reads whole at every window size.
pub(crate) const WIDE: Text = text!("cap.wide");
pub(crate) const HIGH: Text = text!("cap.high");

/// "1", "6.25": `quarters` in key units.
pub fn keys_text(quarters: u32) -> String {
    let places = match quarters % 4 {
        0 => 0,
        2 => 1,
        _ => 2,
    };
    decimal(f64::from(quarters) / 4.0, places)
}

/// "Reset all keys" while some cap has a place of its own: every cap back at its home.
pub fn reset_all<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>) {
    let has_places = !ctx.target.overlay().keys.places.is_empty();
    let Some(picture) = ctx.edit.canvas.fit else { return };
    if has_places && Button::secondary(t!("cap.reset_all")).show(ui).clicked() {
        reshow(ctx, picture, |part| part.places.clear());
    }
}

/// The picked cap's section, with its name as the head, while a shown cap is picked inside the
/// keys (module doc of `super`, The rows); whether it drew one.
pub fn cap_rows<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, is_first: bool) -> bool {
    let shown = ctx.target.overlay().keys.shown();
    let picked = ctx.edit.picked.filter(|key| shown.iter().any(|cap| cap.key == *key));
    let (Some(key), Some(picture)) = (picked, ctx.edit.canvas.fit) else { return false };
    let part = ctx.target.overlay().keys.clone();
    let Some(cell) = super::cell_on_stage(&part, key) else { return false };
    let Some(source) = ctx.source else { return false };
    let board = super::Board::made(&mut ctx.edit.texts.board, &source.overview.names);
    let name = board.index(key).map(|index| board.names[index].clone()).unwrap_or_default();
    panel::section(ui, &name, is_first, |_| {}, |ui| rows(ui, ctx, (picture, key), (cell, &part)));
    true
}

/// The rows of the picked cap `key` at `cell`.
fn rows<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    (picture, key): (egui::Rect, CapKey),
    (cell, part): (CapCell, &bsp_model::clip::overlay::KeysPart),
) {
    let edit = &mut *ctx.edit;
    let relabelled = panel::row(ui, t!("cap.label"), |ui| {
        let size = vec2(ui.available_width(), FIELD);
        field::text_field(ui, &mut edit.label, ("", t!("cap.label_name")), size).changed()
    });
    if relabelled {
        let label = edit.label.trim().to_owned();
        reshow(ctx, picture, |part| {
            let mut caps = part.shown();
            if let Some(cap) = caps.iter_mut().find(|cap| cap.key == key) {
                cap.label = (!label.is_empty()).then_some(label);
            }
            part.caps = Some(caps);
        });
    }
    let texts = &mut ctx.edit.texts;
    let wide = panel::row(ui, WIDE.get(), |ui| {
        let shown = texts.cap_width.of(u32::from(cell.w), keys_text);
        panel::stepper(ui, shown, (t!("cap.narrower"), t!("cap.wider")), t!("cap.width_name"))
    });
    let high = panel::row(ui, HIGH.get(), |ui| {
        let shown = texts.cap_height.of(u32::from(cell.h), keys_text);
        panel::stepper(ui, shown, (t!("cap.lower"), t!("cap.higher")), t!("cap.height_name"))
    });
    if wide != 0 || high != 0 {
        let w = i32::from(cell.w) + i32::from(wide);
        let h = i32::from(cell.h) + i32::from(high);
        place(ctx, picture, key, sized_to(cell, w, h));
    }
    let has_place = part.place_of(key).is_some();
    let (hides, resets) = panel::full_row(ui, |ui| {
        let width = (ui.available_width() - panel::GAP) / 2.0;
        let hides = Button::secondary(t!("cap.hide")).min_width(width).show(ui).clicked();
        let resets =
            has_place && Button::secondary(t!("cap.reset")).min_width(width).show(ui).clicked();
        (hides, resets)
    });
    if hides {
        toggle(ctx, picture, key);
    } else if resets {
        reset(ctx, picture, key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_reads_in_key_units() {
        assert_eq!(keys_text(4), "1");
        assert_eq!(keys_text(25), "6.25");
        assert_eq!(keys_text(6), "1.5");
        assert_eq!(keys_text(2), "0.5");
        assert_eq!(keys_text(40), "10");
    }
}
