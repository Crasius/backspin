//! Vertical scroll areas for padded pages: the content keeps its padding on all sides and a stable
//! gutter on the right for the floating bar, so the bar never sits on the content and nothing
//! shifts when it appears (UL-06).

use egui::{Margin, ScrollArea};

/// A full-size vertical scroll area whose content is padded by `padding` plus the gutter on the
/// right. The padding scrolls with the content, as in a browser page.
pub fn page(id_salt: &str, padding: Margin) -> ScrollArea {
    ScrollArea::vertical().id_salt(id_salt).auto_shrink(false).content_margin(with_gutter(padding))
}

/// [`ui_theme::theme::tokens::SCROLL_GUTTER`] as a margin.
const GUTTER: i8 = 8;

/// `padding` with the scroll gutter added on the right.
pub fn with_gutter(padding: Margin) -> Margin {
    Margin { right: padding.right.saturating_add(GUTTER), ..padding }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::{Margin, Sense, vec2};
    use egui_kittest::Harness;

    use super::page;

    /// The content's width with `rows` rows of 40 points in a 300 point high page.
    fn content_width(rows: usize) -> f32 {
        let width = Rc::new(Cell::new(0.0));
        let seen = width.clone();
        let mut harness = Harness::builder()
            .with_size(vec2(400.0, 300.0))
            .with_context_setup(ui_theme::test_support::install)
            .build_ui(move |ui| {
                page("page", Margin::same(16)).show(ui, |ui| {
                    seen.set(ui.available_width());
                    for _ in 0..rows {
                        ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                    }
                });
            });
        harness.run();
        width.get()
    }

    #[test]
    fn the_content_keeps_its_width_when_the_bar_appears() {
        let (short, long) = (content_width(2), content_width(40));
        assert!((short - long).abs() < 0.5, "without overflow {short}, with overflow {long}");
        assert!(short <= 400.0 - 2.0 * 16.0 - ui_theme::theme::tokens::SCROLL_GUTTER + 0.5);
        assert!(
            (f32::from(super::GUTTER) - ui_theme::theme::tokens::SCROLL_GUTTER).abs()
                < f32::EPSILON
        );
    }
}
