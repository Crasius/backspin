//! One line of text cut to its room with an ellipsis, and whole in its tooltip. Rows lay out their
//! trailing parts first (UL-05) and hand the width that is left to these; game names, clip names
//! and paths never wrap per glyph and never run under a button. The galley comes from
//! `ui_theme::text::line`, so a line drawn every frame allocates nothing (UR-02).
//!
//! The accessible name is always the whole text, also when the painted line is cut.

use std::sync::Arc;

use egui::accesskit::Role;
use egui::{
    Align, Color32, FontId, Galley, Pos2, Rect, Response, Sense, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::TypeRole;

/// `text` in `role` and `color`, cut to the width left in `ui`; the whole text in a tooltip when
/// cut. Takes the text's own width when it fits.
pub fn label(ui: &mut Ui, text: &str, role: TypeRole, color: Color32) -> Response {
    let width = ui.available_width();
    line(ui, text, role.font(), color, width)
}

/// `text` in `font` and `color`, cut to `width`.
pub fn line(ui: &mut Ui, text: &str, font: FontId, color: Color32, width: f32) -> Response {
    let galley = text::line(ui, text, font, color, width.max(0.0));
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    paint_galley(ui, &response, rect.min, &galley, color);
    finish(response, text, galley.elided)
}

/// `text` painted into `rect` (a part of a row the caller laid out), aligned horizontally by
/// `align` and centred vertically; cut to the rect's width. Interacts under `id` for its tooltip.
pub fn in_rect(
    ui: &Ui,
    rect: Rect,
    id: egui::Id,
    (text, font, color): (&str, FontId, Color32),
    align: Align,
) -> Response {
    let galley = text::line(ui, text, font, color, rect.width().max(0.0));
    let x = match align {
        Align::Min => rect.left(),
        Align::Center => rect.center().x - galley.size().x / 2.0,
        Align::Max => rect.right() - galley.size().x,
    };
    let at = pos2(x, rect.center().y - galley.size().y / 2.0);
    let shown = Rect::from_min_size(at, galley.size());
    let response = ui.interact(shown, id, Sense::hover());
    paint_galley(ui, &response, at, &galley, color);
    finish(response, text, galley.elided)
}

/// The width `text` takes uncut in `font`, for rows that plan their room before drawing.
pub fn width(ui: &Ui, text: &str, font: FontId) -> f32 {
    text::line(ui, text, font, Color32::PLACEHOLDER, f32::INFINITY).size().x
}

fn paint_galley(ui: &Ui, response: &Response, at: Pos2, galley: &Arc<Galley>, color: Color32) {
    if ui.is_rect_visible(response.rect) {
        ui.painter().galley(at, Arc::clone(galley), color);
    }
}

fn finish(response: Response, text: &str, is_elided: bool) -> Response {
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    if is_elided { response.on_hover_text(text) } else { response }
}

/// The size of a line of `role` with no text: the height a skeleton line takes.
pub fn line_size(ui: &Ui, role: TypeRole, width: f32) -> egui::Vec2 {
    vec2(width, text::rows_height(ui.ctx(), &role.font(), 1))
}

#[cfg(test)]
mod tests {
    use egui::{Align, Color32, Id, Rect, Sense, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::theme::tokens::TypeRole;

    use super::{in_rect, label};

    const NAME: &str = "Counter-Strike 2 - Premier - Ancient - 13:11 overtime clutch";

    #[test]
    fn elided_text_has_a_tooltip_with_the_whole_text() {
        let mut harness = Harness::builder()
            .with_size(vec2(220.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                label(ui, NAME, TypeRole::Body, Color32::WHITE);
                label(ui, "Valorant", TypeRole::Body, Color32::WHITE);
                let row = Rect::from_min_size(pos2(0.0, 60.0), vec2(120.0, 20.0));
                in_rect(
                    ui,
                    row,
                    Id::unique("in rect"),
                    ("Apex Legends - Kings Canyon", TypeRole::Small.font(), Color32::WHITE),
                    Align::Max,
                );
            });
        harness.run();
        let cut = harness.get_by_label(NAME).rect();
        assert!(cut.width() <= 220.0, "cut to its room: {cut:?}");
        let found = ui_theme::test_support::clip_check::untold_elisions(&mut harness);
        assert!(found.is_empty(), "{found:#?}");
        let found = ui_theme::test_support::clip_check::inspect(&mut harness);
        assert!(found.is_empty(), "{found:#?}");
    }

    /// The probe every clip audit relies on (`clip_check::untold_elisions`) tells a cut text
    /// with a tooltip from one without. The told line is hovered first, so its tooltip must not
    /// count for the next one. Why: a probe that sees a tooltip everywhere keeps every audit
    /// green, and the audits alone cannot show that.
    #[test]
    fn a_cut_text_without_a_tooltip_is_reported_beside_one_that_has_it() {
        const TOLD: &str = "Apex Legends - Kings Canyon - ranked - the final circle";
        let mut harness = Harness::builder()
            .with_size(vec2(220.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                label(ui, TOLD, TypeRole::Body, Color32::WHITE);
                // The cut line `label` paints, with nothing that tells the whole text.
                let (font, width) = (TypeRole::Body.font(), ui.available_width());
                let galley = ui_theme::text::line(ui, NAME, font, Color32::WHITE, width);
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter().galley(rect.min, galley, Color32::WHITE);
            });
        harness.run();
        let found = ui_theme::test_support::clip_check::untold_elisions(&mut harness);
        assert_eq!(found.len(), 1, "{found:#?}");
        let untold = &found[0];
        assert!(untold.contains("Counter-Strike 2"), "the untold line: {untold}");
        assert!(untold.contains("has no tooltip"), "{untold}");
    }
}
