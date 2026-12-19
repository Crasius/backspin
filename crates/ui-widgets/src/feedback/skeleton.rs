//! Placeholders that hold the content's place while it loads: a [`line`](fn@line) is as tall as a line of
//! its type role (the same metric the text uses, `ui_theme::text::rows_height`), a [`block`] as
//! large as the thumbnail it stands for, so nothing moves when the content arrives (UL-04).
//!
//! A soft band sweeps across them while the load is young: a bounded loop (UR-03) shared by all
//! placeholders of one load, so they sweep together and stop together; after its bound, under
//! reduced motion and behind other windows they stand still. Placeholders are decorative: the
//! view says "Loading" once, not per line.

use egui::{Color32, CornerRadius, Id, Rect, Response, Sense, Ui, Vec2, pos2};
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, motion};

/// The sweep's cycle and how long it runs (our own numbers: a load past it shows its own state).
const SHIMMER: motion::Loop = motion::Loop { period: 1.6, bound: 12.0 };
/// The band's width as a share of the placeholder's.
const BAND: f32 = 0.35;
/// A line's bar is a little shorter than the line, as glyphs are shorter than their line box.
const LINE_INSET: f32 = 0.18;

/// One load the placeholders belong to: its id and a generation that changes when a new load of
/// the same view starts (which starts the sweep's bound again).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loading {
    pub id: Id,
    pub generation: u64,
}

/// A line of `role` text `width` wide.
pub fn line(ui: &mut Ui, role: TypeRole, width: f32, loading: Loading) -> Response {
    let size = crate::elide::line_size(ui, role, width);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let bar = rect.shrink2(egui::vec2(0.0, rect.height() * LINE_INSET / 2.0));
    paint(ui, bar, tokens::RADIUS_SMALL.into(), loading);
    response
}

/// A block of `size` (a thumbnail, a waveform) with the card's corners.
pub fn block(ui: &mut Ui, size: Vec2, loading: Loading) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    paint(ui, rect, tokens::RADIUS_MEDIUM.into(), loading);
    response
}

/// A placeholder painted into `rect`, for a view that lays out its own parts.
pub fn paint(ui: &Ui, rect: Rect, radius: CornerRadius, loading: Loading) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let base = palette.field;
    ui.painter().rect_filled(rect, radius, base);
    let Some(phase) = SHIMMER.phase(ui.ctx(), loading.id.with("shimmer"), loading.generation)
    else {
        return;
    };
    // One sweep across the view, so every placeholder of the load shows the same band position.
    let view = ui.clip_rect();
    let band = view.width() * BAND;
    let center = view.left() - band + (view.width() + 2.0 * band) * motion::ease_in_out(phase);
    let lit = Rect::from_min_max(
        pos2(center - band / 2.0, rect.top()),
        pos2(center + band / 2.0, rect.bottom()),
    )
    .intersect(rect);
    if lit.is_positive() {
        let color: Color32 = mix(base, palette.raise, 0.8);
        ui.painter().rect_filled(lit, radius, color);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::{Color32, Id, Rect, vec2};
    use egui_kittest::Harness;
    use ui_theme::theme::tokens::TypeRole;

    use super::{Loading, block, line};
    use crate::elide;

    const TITLE: &str = "Ancient - 13:11 clutch";
    const CAPTION: &str = "2026-11-06 - 0:42 - 184 MB";

    #[test]
    fn a_skeleton_takes_the_rect_of_its_content() {
        let is_loaded = Rc::new(Cell::new(false));
        let rects = Rc::new(Cell::new((Rect::NOTHING, Rect::NOTHING)));
        let (flag, seen) = (is_loaded.clone(), rects.clone());
        let mut harness = Harness::builder()
            .with_size(vec2(480.0, 200.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let loading = Loading { id: Id::unique("clip list"), generation: 1 };
                let row = ui.horizontal(|ui| {
                    if flag.get() {
                        let thumb =
                            ui.allocate_exact_size(vec2(96.0, 54.0), egui::Sense::hover()).0;
                        ui.painter().rect_filled(thumb, 10, Color32::DARK_GRAY);
                        ui.vertical(|ui| {
                            elide::label(ui, TITLE, TypeRole::Body, Color32::WHITE);
                            elide::label(ui, CAPTION, TypeRole::Small, Color32::GRAY);
                        });
                    } else {
                        block(ui, vec2(96.0, 54.0), loading);
                        ui.vertical(|ui| {
                            let title = elide::width(ui, TITLE, TypeRole::Body.font());
                            let caption = elide::width(ui, CAPTION, TypeRole::Small.font());
                            line(ui, TypeRole::Body, title, loading);
                            line(ui, TypeRole::Small, caption, loading);
                        });
                    }
                });
                let (before, after) = seen.get();
                let rect = row.response.rect;
                seen.set(if flag.get() { (before, rect) } else { (rect, after) });
            });
        harness.run();
        is_loaded.set(true);
        harness.run();
        let (skeleton, content) = rects.get();
        assert_eq!(skeleton, content, "the content lands where its skeleton stood");
    }
}
