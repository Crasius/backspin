//! The bar of work that goes on, under its row on a settings card and on the row's own columns.

use egui::{Rect, Ui, UiBuilder, vec2};
use ui_theme::theme::tokens;
use ui_widgets::controls::slider::progress_bar;

/// Draws the bar of `done` steps out of `total`, or of work whose length is not known yet with
/// `None`; `name` says what goes on, for screen readers.
pub fn progress(ui: &mut Ui, steps: Option<(usize, usize)>, name: &str) {
    #[expect(clippy::cast_precision_loss, reason = "a share of a bar of some hundred pixels")]
    let share = steps.map(|(done, total)| done as f32 / total.max(1) as f32);
    bar(ui, share, name);
}

/// The bar of [`progress`] at `share`.
pub(super) fn bar(ui: &mut Ui, share: Option<f32>, name: &str) {
    // As high as the bar and the space under it, not as a row of controls.
    let slot = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0));
    let inner = slot.shrink2(vec2(tokens::SPACE_L, 0.0));
    let mut bar = ui.new_child(UiBuilder::new().max_rect(inner));
    let drawn = progress_bar(&mut bar, share, inner.width().max(0.0), name).rect;
    ui.allocate_space(vec2(slot.width(), drawn.height() + tokens::SPACE_M));
}
