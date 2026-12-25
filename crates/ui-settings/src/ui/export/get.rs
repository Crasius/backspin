//! "What you get" (`super` module doc): the length, what the preset makes of it and the file's
//! size, one line each (`table.get`: 13 px words, 9 above and below, the length 88 wide in the
//! primary ink, the size at the right in the secondary one). A rough or refused result takes the
//! warning ink beside its word.

use bsp_i18n::t;
use bsp_model::settings::ExportPreset;
use egui::accesskit::Role;
use egui::{Sense, Ui, WidgetInfo, pos2};
use ui_theme::text;
use ui_theme::theme::{
    self,
    tokens::{self, TypeRole},
};

use super::{plain_row, title};
use crate::logic::export::{self as logic, SAMPLE_HEAD};
use crate::ui::card;

/// A line: 9 above and below the 13 px words' 18 px line (`TypeRole::Body`).
const LINE: f32 = 36.0;
/// The length's column (`td:first-child { width: 88px }`, its 16 padding inside).
const LENGTH: f32 = 88.0;
const PAD_X: f32 = tokens::SPACE_L;

/// The card of `preset`.
pub(super) fn show(ui: &mut Ui, preset: &ExportPreset) {
    title(ui, t!("export.get"));
    card::card(ui, Some(SAMPLE_HEAD.get()), |ui, _| {
        let palette = theme::palette(ui.ctx());
        for (index, outcome) in logic::what_you_get(preset).into_iter().enumerate() {
            let rect = if index == 0 {
                ui.allocate_exact_size(egui::vec2(ui.available_width(), LINE), Sense::hover()).0
            } else {
                plain_row(ui, LINE, Sense::hover()).0
            };
            let font = TypeRole::Body.font();
            let middle = rect.center().y;
            let size =
                text::line(ui, &outcome.size, font.clone(), palette.text_secondary, f32::INFINITY);
            let size_left = rect.right() - PAD_X - size.size().x;
            let length =
                text::line(ui, &outcome.length, font.clone(), palette.text_primary, LENGTH);
            let left = rect.left() + PAD_X;
            let result_left = left + LENGTH;
            let ink = if outcome.is_rough { palette.warning } else { palette.text_strong };
            let room = (size_left - result_left - tokens::SPACE_M).max(0.0);
            let result = text::line(ui, &outcome.result, font, ink, room);
            for (galley, x, color) in [
                (length, left, palette.text_primary),
                (result, result_left, ink),
                (size, size_left, palette.text_secondary),
            ] {
                ui.painter().galley(pos2(x, middle - galley.size().y / 2.0), galley, color);
            }
            let words = if outcome.size.is_empty() {
                format!("{}: {}", outcome.length, outcome.result)
            } else {
                format!("{}: {}, {}", outcome.length, outcome.result, outcome.size)
            };
            let node =
                ui.interact(rect, ui.make_persistent_id(("export get", index)), Sense::hover());
            node.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.as_str()));
        }
    });
}
