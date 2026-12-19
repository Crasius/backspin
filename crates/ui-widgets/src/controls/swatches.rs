//! A row of colour swatches: one square per colour, the chosen one ringed (the Customize popover's
//! Colour and Plate rows).
//!
//! The colours are content (an overlay's line, a plate), so the caller hands them in; the ring,
//! the edge and the focus ring are the theme's. Each swatch is a button named by its colour's
//! name, so a choice never rests on the colour alone, and the chosen one is told as selected.

use egui::accesskit::Role;
use egui::{Color32, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, vec2};
use ui_theme::theme::{self, tokens};

/// A swatch's corner radius and the gap between two.
const RADIUS: u8 = tokens::RADIUS_SMALL;
const GAP: f32 = tokens::SPACE_S;

/// The width [`swatches`] takes for `count` colours.
pub fn swatches_width(count: usize) -> f32 {
    let count = f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    count * tokens::SWATCH + (count - 1.0).max(0.0) * GAP
}

/// One swatch per colour of `colours` (the colour and its name), `chosen` ringed; the index the
/// user picked, if they picked one. `name` says what the colours are for ("Line colour").
pub fn swatches(
    ui: &mut Ui,
    colours: &[(Color32, &str)],
    chosen: Option<usize>,
    name: &str,
) -> Option<usize> {
    let mut picked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (index, (colour, colour_name)) in colours.iter().enumerate() {
            let is_chosen = chosen == Some(index);
            if swatch(ui, *colour, (name, colour_name), is_chosen).clicked() && !is_chosen {
                picked = Some(index);
            }
        }
    });
    picked
}

fn swatch(
    ui: &mut Ui,
    colour: Color32,
    (name, colour_name): (&str, &str),
    chosen: bool,
) -> Response {
    let palette = theme::palette(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(tokens::SWATCH, tokens::SWATCH), Sense::click());
    response.widget_info(|| {
        let label = format!("{name}: {colour_name}");
        WidgetInfo::selected(Role::RadioButton, response.enabled(), chosen, label)
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, RADIUS, colour);
        // A dark or a light swatch still shows its edge on the popover's ground.
        let edge = Stroke::new(1.0, palette.edge_strong);
        painter.rect_stroke(rect, RADIUS, edge, StrokeKind::Inside);
        if chosen {
            let ring = Stroke::new(tokens::RING_WIDTH, palette.inverse);
            painter.rect_stroke(
                rect.expand(tokens::FOCUS_GAP),
                RADIUS + 2,
                ring,
                StrokeKind::Outside,
            );
        }
        crate::focus::ring_control(ui, &response, rect);
    }
    response.on_hover_text(colour_name)
}

#[cfg(test)]
mod tests {
    use egui::Color32;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::cell::Cell;
    use std::rc::Rc;

    use super::{swatches, swatches_width};

    #[test]
    fn a_click_picks_a_swatch_and_the_chosen_one_is_told_as_selected() {
        let chosen = Rc::new(Cell::new(0_usize));
        let shared = Rc::clone(&chosen);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(300.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let colours = [(Color32::WHITE, "White"), (Color32::BLUE, "Blue")];
                if let Some(index) = swatches(ui, &colours, Some(shared.get()), "Line colour") {
                    shared.set(index);
                }
            });
        harness.run();
        let white = harness.get_by_label("Line colour: White");
        assert_eq!(white.rect().size(), egui::vec2(20.0, 20.0));
        let blue = harness.get_by_label("Line colour: Blue");
        assert_eq!(blue.rect().left() - white.rect().right(), 8.0, "the gap");
        assert_eq!(swatches_width(2), 48.0);
        blue.click();
        harness.run();
        assert_eq!(chosen.get(), 1);
        let blue = harness.get_by_label("Line colour: Blue");
        assert_eq!(blue.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    }
}
