//! The egui style built from a palette and the tokens: widget fills and strokes, text styles,
//! spacing, scroll bars, tooltips. egui keeps one style per theme; both are set once at start
//! ([`super::activate`]), so a theme change is one switch of egui's theme, not a rebuild.
//!
//! Flat content has no elevation; only floating layers (menus, tooltips, toasts, dialogs) get one
//! soft shadow ([`popup_shadow`], `0 12px 32px` at 55 % black in the dark palette).

use egui::style::{ScrollAnimation, ScrollStyle};
use egui::{CornerRadius, CursorIcon, Margin, Rangef, Shadow, Stroke, Style, TextStyle, Visuals};

use super::Palette;
use super::tokens::{
    DISABLED_ALPHA, RADIUS_CONTROL, RADIUS_MEDIUM, ROW_CONTROL, SCROLL_BAR_WIDTH, SPACE_M, SPACE_S,
    SPACE_XS, TypeRole,
};

/// How far one wheel notch scrolls, in points: egui's 40 (`InputOptions::default`, egui#461) raised
/// by 30 % three times (egui's felt too slow: 52, then 68, then 68 × 1.3 = 88.4, rounded to 88).
/// winit on Windows hands every wheel and touchpad scroll over in lines (`WM_MOUSEWHEEL` as
/// `LineDelta`), so this one number paces every scroll area of the app.
pub const WHEEL_LINE: f32 = 88.0;

/// Floating layers: menus, tooltips, toasts, dialogs.
pub fn popup_shadow(palette: &Palette) -> Shadow {
    Shadow { offset: [0, 12], blur: 32, spread: 0, color: palette.shadow }
}

/// The frame of a floating layer: menu, tooltip, toast (control fill, edge border, radius 10).
pub fn popup_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.control)
        .stroke(Stroke::new(1.0, palette.edge))
        .corner_radius(RADIUS_MEDIUM)
        .shadow(popup_shadow(palette))
}

/// [`popup_frame`] around a few words: what a drop does, how large the app is shown. The popup frame
/// itself has no room around what is in it, for menus whose rows reach its edge.
pub fn words_frame(palette: &Palette) -> egui::Frame {
    popup_frame(palette).inner_margin(WORDS_MARGIN)
}

/// Around the words in a floating frame.
const WORDS_MARGIN: Margin = Margin::symmetric(10, 6);

/// The popup frame as one shape whose outer edge is `rect`, for floating layers that place
/// themselves (the context menu, toasts). `Frame::paint` lays the outline around the rect it
/// gets, so the rect shrinks by the outline first.
pub fn popup_shape(palette: &Palette, rect: egui::Rect) -> egui::Shape {
    let frame = popup_frame(palette);
    frame.paint(rect.shrink(frame.stroke.width))
}

/// `style` with `palette` and the tokens applied; its `animation_time` stays (reduced motion
/// owns it, [`super::motion::set_reduced`]).
pub fn styled(mut style: Style, palette: &Palette) -> Style {
    style.visuals = visuals(palette);
    style.text_styles = [
        (TextStyle::Small, TypeRole::Small.font()),
        (TextStyle::Body, TypeRole::Body.font()),
        (TextStyle::Button, TypeRole::Control.font()),
        (TextStyle::Heading, TypeRole::Heading.font()),
        (TextStyle::Monospace, egui::FontId::monospace(TypeRole::Body.size())),
    ]
    .into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = egui::vec2(SPACE_S, SPACE_S);
    spacing.button_padding = egui::vec2(SPACE_M, SPACE_XS);
    spacing.interact_size.y = ROW_CONTROL;
    spacing.menu_margin = Margin::same(6);
    spacing.window_margin = Margin::same(16);
    spacing.icon_spacing = 6.0;
    spacing.tooltip_width = 360.0;
    spacing.scroll = scroll_style();
    style.scroll_animation = ScrollAnimation::new(2400.0, Rangef::new(0.12, 0.3));
    style.interaction.tooltip_delay = 0.35;
    style.interaction.tooltip_grace_time = 0.3;
    style.interaction.selectable_labels = false;
    style.url_in_tooltip = false;
    style.explanation_tooltips = false;
    style
}

fn visuals(palette: &Palette) -> Visuals {
    let mut visuals = if palette.is_dark { Visuals::dark() } else { Visuals::light() };
    visuals.override_text_color = Some(palette.text_primary);
    visuals.weak_text_color = Some(palette.text_secondary);
    visuals.panel_fill = palette.frame;
    visuals.window_fill = palette.control;
    visuals.extreme_bg_color = palette.field;
    visuals.text_edit_bg_color = Some(palette.field);
    visuals.faint_bg_color = palette.panel;
    visuals.code_bg_color = palette.field;
    visuals.window_stroke = Stroke::new(1.0, palette.edge);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_MEDIUM);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_MEDIUM);
    visuals.hyperlink_color = palette.accent;
    visuals.selection.bg_fill = palette.selection;
    // Also the focused outline of text inputs: a 2 px accent ring.
    visuals.selection.stroke = Stroke::new(2.0, palette.accent);
    visuals.text_cursor.stroke = Stroke::new(1.5, palette.text_primary);
    visuals.warn_fg_color = palette.warning;
    visuals.error_fg_color = palette.error;
    visuals.popup_shadow = popup_shadow(palette);
    visuals.window_shadow = popup_shadow(palette);
    visuals.window_highlight_topmost = false;
    visuals.interact_cursor = Some(CursorIcon::PointingHand);
    visuals.slider_trailing_fill = true;
    visuals.indent_has_left_vline = false;
    visuals.disabled_alpha = DISABLED_ALPHA;
    let corner = CornerRadius::same(RADIUS_CONTROL);
    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = palette.panel;
    widgets.noninteractive.weak_bg_fill = palette.panel;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.line);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text_primary);
    widgets.noninteractive.corner_radius = corner;
    widgets.inactive.bg_fill = palette.field;
    widgets.inactive.weak_bg_fill = palette.field;
    widgets.inactive.bg_stroke = Stroke::new(1.0, palette.line_strong);
    widgets.inactive.fg_stroke = Stroke::new(1.0, palette.text_primary);
    widgets.inactive.corner_radius = corner;
    widgets.inactive.expansion = 0.0;
    widgets.hovered.bg_fill = palette.raise;
    widgets.hovered.weak_bg_fill = palette.raise;
    widgets.hovered.bg_stroke = Stroke::new(1.0, palette.edge_strong);
    widgets.hovered.fg_stroke = Stroke::new(1.0, palette.text_primary);
    widgets.hovered.corner_radius = corner;
    widgets.hovered.expansion = 0.0;
    // Pressed, and egui's look for a focused button: close to hover so a click never leaves a
    // button looking stuck; keyboard focus gets its own ring (ui-widgets `focus`).
    widgets.active.bg_fill = palette.raise;
    widgets.active.weak_bg_fill = palette.raise;
    widgets.active.bg_stroke = Stroke::new(1.0, palette.edge_strong);
    widgets.active.fg_stroke = Stroke::new(1.0, palette.text_primary);
    widgets.active.corner_radius = corner;
    widgets.active.expansion = 0.0;
    widgets.open = widgets.hovered;
    visuals
}

/// Thin overlay bars that fade in while the pointer is over the area and widen on hover.
fn scroll_style() -> ScrollStyle {
    let mut scroll = ScrollStyle::floating();
    scroll.bar_width = SCROLL_BAR_WIDTH;
    scroll.floating_width = SCROLL_BAR_WIDTH / 2.0;
    scroll.handle_min_length = 32.0;
    scroll.bar_inner_margin = 2.0;
    scroll.active_background_opacity = 0.0;
    scroll.interact_background_opacity = 0.25;
    scroll.active_handle_opacity = 0.45;
    scroll.interact_handle_opacity = 0.8;
    scroll.fade.strength = 0.0;
    scroll
}
