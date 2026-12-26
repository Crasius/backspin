//! The toolbar slot that says whether a view's data is being refreshed (a library rescan): empty
//! while idle, a spinner and a short text while it runs, the failure and a Retry when it failed.
//! The slot has one width in every state, so the toolbar around it never shifts, and the text is
//! cut to it with its whole sentence in a tooltip.

use bsp_i18n::t;
use egui::{Align, Layout, Rect, Response, Sense, Ui, vec2};
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};

use crate::controls::buttons::{self, Button};

/// What the slot shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh<'a> {
    Idle,
    /// Running: "Scanning 214 clips…".
    Updating(&'a str),
    /// Failed: the reason in a few words ("Scan failed: folder locked").
    Failed(&'a str),
}

/// The slot, `width` wide, right-aligned content; true when the user clicked Retry.
pub fn refresh_status(ui: &mut Ui, state: Refresh<'_>, width: f32) -> bool {
    let (rect, _) =
        ui.allocate_exact_size(vec2(width, tokens::CONTROL_HEIGHT_SMALL), Sense::hover());
    let mut retry = false;
    crate::within(ui, rect, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = tokens::SPACE_XS;
            match state {
                Refresh::Idle => {}
                Refresh::Updating(text) => {
                    let (slot, response) =
                        ui.allocate_exact_size(vec2(icons::SIZE, icons::SIZE), Sense::hover());
                    show_text(ui, text, theme::palette(ui.ctx()).text_secondary, 0.0);
                    spin(ui, &response, slot);
                }
                Refresh::Failed(text) => {
                    retry = Button::icon(icons::ARROW_CLOCKWISE, t!("refresh.retry"))
                        .show(ui)
                        .clicked();
                    let palette = theme::palette(ui.ctx());
                    show_text(ui, text, palette.error, icons::SIZE + tokens::SPACE_XS);
                    crate::glyph::decorative(ui, icons::WARNING_CIRCLE, icons::SIZE, palette.error);
                }
            }
        });
    });
    retry
}

fn spin(ui: &Ui, response: &Response, slot: Rect) {
    buttons::spinner(
        ui,
        response.id.with("spinner"),
        slot,
        theme::palette(ui.ctx()).text_secondary,
    );
}

/// The text in the room the slot has left less `reserve` (an icon still to come before it).
fn show_text(ui: &mut Ui, text: &str, color: egui::Color32, reserve: f32) {
    let room = (ui.available_width() - reserve).max(0.0);
    crate::elide::line(ui, text, TypeRole::Small.font(), color, room);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::{Rect, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::{Refresh, refresh_status};

    #[test]
    fn the_slot_keeps_its_width_and_a_failure_offers_retry() {
        let state = Rc::new(Cell::new(0_u8));
        let after = Rc::new(Cell::new((Rect::NOTHING, false)));
        let (which, seen) = (state.clone(), after.clone());
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 80.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                ui.horizontal(|ui| {
                    let refresh = match which.get() {
                        0 => Refresh::Idle,
                        1 => Refresh::Updating("Scanning 214 clips in D:\\Clips\\Counter-Strike 2"),
                        _ => Refresh::Failed("Scan failed: folder locked"),
                    };
                    let retried = refresh_status(ui, refresh, 220.0);
                    let marker = ui.label("Settings").rect;
                    seen.set((marker, seen.get().1 || retried));
                });
            });
        let mut markers = Vec::new();
        for step in 0..3 {
            state.set(step);
            harness.run();
            markers.push(after.get().0);
        }
        assert!(
            markers.windows(2).all(|pair| pair.first() == pair.last()),
            "nothing after the slot moves: {markers:?}"
        );
        harness.get_by_label("Retry").click();
        harness.run();
        assert!(after.get().1, "Retry reaches the caller");
        let found = ui_theme::test_support::clip_check::untold_elisions(&mut harness);
        assert!(found.is_empty(), "{found:#?}");
    }
}
