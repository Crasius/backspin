//! The page's wrapped text: details, messages, paragraphs and log entries laid out through
//! [`wrapped`], `ui_theme::text`'s galley cache (UR-01, UR-02) with a browser's baseline.

use std::sync::Arc;

use egui::{Align, Color32, FontId, Galley, Ui};

/// `text` in `font` and `color`, wrapped at `width`; allocates only for a text not laid out in
/// the last two passes.
pub(crate) fn wrapped(
    ui: &Ui,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    ui_theme::text::wrapped(ui, text, (font, color), (width.max(1.0), usize::MAX, Align::LEFT))
}
