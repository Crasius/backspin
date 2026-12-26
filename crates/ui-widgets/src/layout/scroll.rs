//! The margin of a padded page that scrolls vertically: the content keeps its padding on all sides
//! and a stable gutter on the right for the floating bar, so the bar never sits on the content and
//! nothing shifts when it appears (UL-06).

use egui::Margin;

/// [`ui_theme::theme::tokens::SCROLL_GUTTER`] as a margin.
const GUTTER: i8 = 8;

/// `padding` with the scroll gutter added on the right.
pub fn with_gutter(padding: Margin) -> Margin {
    Margin { right: padding.right.saturating_add(GUTTER), ..padding }
}
