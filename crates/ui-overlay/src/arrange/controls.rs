//! The rows inside a layer's pieces (module doc of `super`, The rows): the picked piece's section,
//! which stands on top of the inspector's ([`piece_rows`]: its label, its width and height, and the
//! buttons that hide it and send it home), and "Reset all" ([`reset_all`]) beside the picker.

use backspin_contract::layer::UNIT;
use bsp_i18n::decimal;
use bsp_model::clip::overlay::CapCell;
use egui::{Rect, Ui, vec2};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::field;

use super::grid::sized_to;
use super::{FIELD, Of, place, reset, reshow, toggle};
use crate::layers::LayerOf;
use crate::panel;
use crate::pieces::{PieceKey, Shows};
use crate::{Ctx, Target};

/// "1", "6.25": `quarters` in units.
pub fn units_text(quarters: u32) -> String {
    let places = match quarters % 4 {
        0 => 0,
        2 => 1,
        _ => 2,
    };
    decimal(f64::from(quarters) / f64::from(UNIT), places)
}

/// "Reset all keys" while some piece has a place of its own: every one back at its home.
pub fn reset_all<T: Target>(ui: &mut Ui, ctx: &mut Ctx<'_, T>, layer: &LayerOf) {
    let Some(of) = Of::new(layer) else { return };
    let has_places = !of.shows(ctx).places.is_empty();
    let Some(picture) = ctx.edit.canvas.fit else { return };
    let words = of.pieces.words.reset_all.as_str();
    if has_places && Button::secondary(words).show(ui).clicked() {
        reshow(ctx, of, picture, |shows| shows.places.clear());
    }
}

/// The picked piece's section, with its name as the head, while a shown one is picked on the stage
/// of `layer` (module doc of `super`, The rows); whether it drew one.
pub fn piece_rows<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    layer: &LayerOf,
    is_first: bool,
) -> bool {
    let (Some(of), Some(source)) = (Of::new(layer), ctx.source) else { return false };
    let shows = of.shows(ctx);
    let picked = ctx.edit.picked.filter(|key| shows.shown().iter().any(|own| own.key == *key));
    let (Some(key), Some(picture)) = (picked, ctx.edit.canvas.fit) else { return false };
    let Some(cell) = of.cell_on_stage(&shows, key) else { return false };
    let board = ctx.edit.texts.board(layer, source);
    let name = board.map(|board| board.name(key, true).to_owned()).unwrap_or_default();
    let at = (picture, key, cell);
    panel::section(ui, &name, is_first, |_| {}, |ui| rows(ui, ctx, of, at, &shows));
    true
}

/// The rows of the picked piece `key` at `cell`.
fn rows<T: Target>(
    ui: &mut Ui,
    ctx: &mut Ctx<'_, T>,
    of: Of<'_>,
    (picture, key, cell): (Rect, PieceKey, CapCell),
    shows: &Shows,
) {
    let words = of.pieces.words.as_ref();
    let edit = &mut *ctx.edit;
    let relabelled = panel::row(ui, &words.label, |ui| {
        let size = vec2(ui.available_width(), FIELD);
        field::text_field(ui, &mut edit.label, ("", &words.label_name), size).changed()
    });
    if relabelled {
        let label = edit.label.trim().to_owned();
        reshow(ctx, of, picture, |shows| {
            let mut own = shows.shown().to_vec();
            if let Some(own) = own.iter_mut().find(|own| own.key == key) {
                own.label = (!label.is_empty()).then_some(label);
            }
            shows.own = Some(own);
        });
    }
    let texts = &mut ctx.edit.texts;
    let wide = panel::row(ui, &words.wide, |ui| {
        let units = texts.piece_width.of(u32::from(cell.w), units_text);
        panel::stepper(ui, units, (&words.narrower, &words.wider), &words.width_name)
    });
    let high = panel::row(ui, &words.high, |ui| {
        let units = texts.piece_height.of(u32::from(cell.h), units_text);
        panel::stepper(ui, units, (&words.lower, &words.higher), &words.height_name)
    });
    if wide != 0 || high != 0 {
        let w = i32::from(cell.w) + i32::from(wide);
        let h = i32::from(cell.h) + i32::from(high);
        place(ctx, of, picture, (key, sized_to(cell, w, h)));
    }
    let has_place = shows.place_of(key).is_some();
    let (hides, resets) = panel::full_row(ui, |ui| {
        let width = (ui.available_width() - panel::GAP) / 2.0;
        let hides = Button::secondary(&words.hide).min_width(width).show(ui).clicked();
        let resets =
            has_place && Button::secondary(&words.reset).min_width(width).show(ui).clicked();
        (hides, resets)
    });
    if hides {
        toggle(ctx, of, picture, key);
    } else if resets {
        reset(ctx, of, picture, key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_reads_in_key_units() {
        assert_eq!(units_text(4), "1");
        assert_eq!(units_text(25), "6.25");
        assert_eq!(units_text(6), "1.5");
        assert_eq!(units_text(2), "0.5");
        assert_eq!(units_text(40), "10");
    }
}
