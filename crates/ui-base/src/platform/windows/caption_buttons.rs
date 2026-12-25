//! The caption buttons the app draws at the right end of the page head ([`show`], placed by
//! [`super::title_bar`]): minimize, maximize/restore and close drawn like Windows 11's: 46 px wide,
//! the head's height above its line, one-pixel glyphs, a subtle wash on hover, the red close
//! button, dimmed glyphs while the window is inactive. At rest they stand on the frame colour, the
//! page's own, so a settings page that scrolls under the head's right end passes behind them. The
//! glyphs are drawn shapes rather than Segoe Fluent Icons: the app reads no system font.
//!
//! The pointer never reaches egui over these buttons: they answer `HTMINBUTTON` / `HTMAXBUTTON`
//! / `HTCLOSE` (the maximize code opens Snap Layouts), so the hover and press state comes from
//! the window procedure ([`super::caption::pointer`]). Screen readers still get three buttons
//! whose default action runs the same command.

use bsp_i18n::t;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, ViewportCommand, pos2, vec2};

use super::caption;
use super::hit_test::CaptionButton;
use ui_theme::narrow;
use ui_theme::theme::{self, Palette, motion, palette::mix, tokens};

const BUTTON_WIDTH: f32 = tokens::CAPTION_BUTTON_WIDTH;
/// Glyph size of the system's caption buttons.
const GLYPH_SIZE: f32 = 10.0;
const CLOSE_RED: Color32 = Color32::from_rgb(0xC4, 0x2B, 0x1C);
/// Windows 11 shows the button's name after this long a hover.
const TOOLTIP_DELAY: f64 = 0.5;

/// Which caption button the pointer is over and which one it holds down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonPointer {
    pub hovered: Option<CaptionButton>,
    pub pressed: Option<CaptionButton>,
}

impl ButtonPointer {
    pub const NONE: Self = Self { hovered: None, pressed: None };
}

/// Paints the three buttons side by side in `bar`; returns their rects (minimize, maximize,
/// close) for the hit test.
pub(super) fn show(ui: &mut Ui, bar: Rect) -> [Rect; 3] {
    let ctx = ui.ctx().clone();
    let (is_maximized, is_active) = ctx.input(|input| {
        let viewport = input.viewport();
        (viewport.maximized.unwrap_or(false), viewport.focused.unwrap_or(true))
    });
    let pointer = caption::pointer();
    let hover_started = hover_started(&ctx, pointer.hovered);
    let rects = CaptionButton::ALL.map(|button| {
        let from_right = match button {
            CaptionButton::Minimize => 3.0,
            CaptionButton::Maximize => 2.0,
            CaptionButton::Close => 1.0,
        };
        Rect::from_min_max(
            pos2(bar.right() - BUTTON_WIDTH * from_right, bar.top()),
            pos2(bar.right() - BUTTON_WIDTH * (from_right - 1.0), bar.bottom()),
        )
    });
    for (button, rect) in CaptionButton::ALL.into_iter().zip(rects) {
        let label = match button {
            CaptionButton::Minimize => t!("caption.minimize"),
            CaptionButton::Maximize if is_maximized => t!("caption.restore"),
            CaptionButton::Maximize => t!("caption.maximize"),
            CaptionButton::Close => t!("caption.close"),
        };
        // Click without focus: native caption buttons are not in the Tab order (Alt+Space is).
        let response = ui.interact(
            rect,
            ui.scope_id().with(("caption_button", button_index(button))),
            Sense::CLICK,
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let is_hovered = pointer.hovered == Some(button);
        let hover = motion::fade(&ctx, response.id.with("hover"), is_hovered, motion::FAST);
        let is_pressed = pointer.pressed == Some(button);
        paint(ui, rect, button, is_maximized, State { hover, is_pressed, is_active });
        // Maximize shows Snap Layouts on hover instead of a tooltip.
        if is_hovered
            && button != CaptionButton::Maximize
            && let Some(started) = hover_started
        {
            let waited = ctx.input(|input| input.time) - started;
            if waited >= TOOLTIP_DELAY {
                response.show_tooltip_text(label);
            } else {
                ctx.request_repaint_after_secs(narrow(TOOLTIP_DELAY - waited));
            }
        }
        if response.clicked() {
            ctx.send_viewport_cmd(match button {
                CaptionButton::Minimize => ViewportCommand::Minimized(true),
                CaptionButton::Maximize => ViewportCommand::Maximized(!is_maximized),
                CaptionButton::Close => ViewportCommand::Close,
            });
        }
    }
    rects
}

fn button_index(button: CaptionButton) -> u8 {
    match button {
        CaptionButton::Minimize => 0,
        CaptionButton::Maximize => 1,
        CaptionButton::Close => 2,
    }
}

#[derive(Clone, Copy)]
struct State {
    /// 0..1, eased.
    hover: f32,
    is_pressed: bool,
    is_active: bool,
}

fn paint(ui: &Ui, rect: Rect, button: CaptionButton, is_maximized: bool, state: State) {
    let palette = theme::palette(ui.ctx());
    let (fill, glyph) = colors(&palette, button, state);
    ui.painter().rect_filled(rect, 0, palette.frame);
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 0, fill);
    }
    draw_glyph(ui, snap(ui, rect.center()), button, is_maximized, glyph);
}

/// Background and glyph colour: Windows 11's subtle fills (hover, then the lighter pressed one
/// with a dimmed glyph), solid red under a white glyph for close.
fn colors(palette: &Palette, button: CaptionButton, state: State) -> (Color32, Color32) {
    let rest_glyph = if state.is_active { palette.text_primary } else { palette.text_faint };
    if button == CaptionButton::Close {
        if state.is_pressed {
            return (CLOSE_RED.gamma_multiply(0.9), Color32::WHITE.gamma_multiply(0.7));
        }
        return (
            CLOSE_RED.gamma_multiply(state.hover),
            mix(rest_glyph, Color32::WHITE, state.hover),
        );
    }
    if state.is_pressed {
        return (palette.pressed, palette.text_secondary);
    }
    (palette.hover.gamma_multiply(state.hover), mix(rest_glyph, palette.text_primary, state.hover))
}

/// The glyphs as one-pixel shapes.
fn draw_glyph(ui: &Ui, center: Pos2, button: CaptionButton, is_maximized: bool, color: Color32) {
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    let stroke = Stroke::new(pixel, color);
    let half = GLYPH_SIZE / 2.0;
    let painter = ui.painter();
    match button {
        CaptionButton::Minimize => {
            painter.hline((center.x - half)..=(center.x + half), center.y, stroke);
        }
        CaptionButton::Maximize if is_maximized => {
            // The front window, and the edges of the one behind it that stick out top and right.
            let front = Rect::from_min_size(
                pos2(center.x - half, center.y - half + 2.0),
                vec2(GLYPH_SIZE - 2.0, GLYPH_SIZE - 2.0),
            );
            painter.rect_stroke(front, 1, stroke, egui::StrokeKind::Inside);
            let back = vec![
                pos2(front.left() + 2.0, front.top()),
                pos2(front.left() + 2.0, center.y - half),
                pos2(center.x + half, center.y - half),
                pos2(center.x + half, front.bottom() - 2.0),
                pos2(front.right(), front.bottom() - 2.0),
            ];
            painter.line(back, stroke);
        }
        CaptionButton::Maximize => {
            painter.rect_stroke(
                Rect::from_center_size(center, vec2(GLYPH_SIZE, GLYPH_SIZE)),
                1,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        CaptionButton::Close => {
            painter.line_segment([center + vec2(-half, -half), center + vec2(half, half)], stroke);
            painter.line_segment([center + vec2(-half, half), center + vec2(half, -half)], stroke);
        }
    }
}

/// Rounds a point to the physical pixel grid, so one-pixel glyph strokes stay sharp.
fn snap(ui: &Ui, point: Pos2) -> Pos2 {
    let pixels_per_point = ui.ctx().pixels_per_point();
    pos2(
        (point.x * pixels_per_point).round() / pixels_per_point,
        (point.y * pixels_per_point).round() / pixels_per_point,
    )
}

/// Input time the pointer came to rest on the current button, for the tooltip delay.
fn hover_started(ctx: &egui::Context, hovered: Option<CaptionButton>) -> Option<f64> {
    let id = egui::Id::unique("caption_button_hover_started");
    let now = ctx.input(|input| input.time);
    ctx.data_mut(|data| {
        let entry = data.get_temp_mut_or_insert_with(id, || (hovered, now));
        if entry.0 != hovered {
            *entry = (hovered, now);
        }
        hovered.map(|_| entry.1)
    })
}
