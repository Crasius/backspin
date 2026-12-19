//! The buttons on the picture:
//!
//! - [`IconButton`] (`.ib`): an icon on no fill, white at 10 % under the pointer and at 16 % while
//!   held or switched on; its icon in the control colour, white under the pointer. Sizes
//!   ([`Size`]): 40 in the rows, 48 for the back button, 32 in a sound row, 36 in the trim bar,
//!   28 wide for the sound caret.
//! - [`play_disc`] (`.play`): the 48 round disc in the light inverse fill with a dark icon.
//! - [`text_button`] (`.btn`): words on the light fill (primary) or on white at 8 % inside a
//!   1 px white edge at 12 % (secondary), 40 high, or 36 (`.btn-sm`).
//! - [`speeds`] (`.seg`): the speeds as segments on white at 8 %, the chosen one light.
//!
//! Each is one keyboard stop with the keyboard's focus ring and reads as a button (a switched
//! one as toggled) to screen readers.

use egui::accesskit::Role;
use egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::icons::{self, Icon};
use ui_theme::theme::palette::mix;
use ui_theme::theme::tokens::full;

use super::{PALETTE, white};

/// An icon button's size (module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// 40, 10 px corners, a 20 px icon.
    Row,
    /// 48, 12 px corners, a 22 px icon: the back button.
    Large,
    /// 32, 8 px corners, an 18 px icon: a sound row's mute.
    Track,
    /// 36, 9 px corners, a 20 px icon: the trim bar's Loop.
    Bar,
    /// 28 by 40: the sound caret.
    Caret,
}

impl Size {
    fn parts(self) -> (egui::Vec2, u8, f32) {
        match self {
            Self::Row => (vec2(full::BUTTON, full::BUTTON), full::BUTTON_RADIUS, full::BUTTON_ICON),
            Self::Large => (
                vec2(full::BUTTON_LARGE, full::BUTTON_LARGE),
                full::BUTTON_LARGE_RADIUS,
                full::BUTTON_LARGE_ICON,
            ),
            Self::Track => (
                vec2(full::BUTTON_ROW, full::BUTTON_ROW),
                full::BUTTON_ROW_RADIUS,
                full::BUTTON_ROW_ICON,
            ),
            Self::Bar => (
                vec2(full::BUTTON_BAR, full::BUTTON_BAR),
                full::BUTTON_BAR_RADIUS,
                full::BUTTON_ICON,
            ),
            Self::Caret => {
                (vec2(full::CARET_WIDTH, full::BUTTON), full::BUTTON_RADIUS, full::BUTTON_ICON)
            }
        }
    }
}

/// An icon button on the picture (module doc).
#[derive(Debug, Clone, Copy)]
pub struct IconButton<'a> {
    icon: Icon,
    name: &'a str,
    size: Size,
    tooltip: Option<&'a str>,
    toggled: Option<bool>,
    /// A switch whose on state shows in its icon alone (the favourite's filled star).
    is_lit: bool,
    ink: Option<Color32>,
    is_enabled: bool,
}

impl<'a> IconButton<'a> {
    /// A [`Size::Row`] button showing `icon`, read as `name`.
    pub fn new(icon: Icon, name: &'a str) -> Self {
        Self {
            icon,
            name,
            size: Size::Row,
            tooltip: None,
            toggled: None,
            is_lit: false,
            ink: None,
            is_enabled: true,
        }
    }

    #[must_use]
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// The words under the pointer: the label and its key ("Next clip (Right)").
    #[must_use]
    pub fn tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// A switch: on shows the pressed fill and reads as toggled.
    #[must_use]
    pub fn on(mut self, is_on: bool) -> Self {
        self.toggled = Some(is_on);
        self
    }

    /// A switch whose on state its icon shows (the favourite's filled star): it reads as toggled
    /// and takes no pressed fill.
    #[must_use]
    pub fn lit(mut self, is_on: bool) -> Self {
        self.toggled = Some(is_on);
        self.is_lit = true;
        self
    }

    /// The icon's colour in place of the control colour (the favourite's yellow).
    #[must_use]
    pub fn ink(mut self, ink: Color32) -> Self {
        self.ink = Some(ink);
        self
    }

    /// A button that cannot act now stays, greyed (UL-08).
    #[must_use]
    pub fn enabled(mut self, is_enabled: bool) -> Self {
        self.is_enabled = is_enabled;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let (size, radius, icon_size) = self.size.parts();
        let sense = if self.is_enabled { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        let is_on = self.toggled == Some(true) && !self.is_lit;
        response.widget_info(|| match self.toggled {
            Some(is_on) => WidgetInfo::selected(Role::Button, self.is_enabled, is_on, self.name),
            None => WidgetInfo::labeled(Role::Button, self.is_enabled, self.name),
        });
        if ui.is_rect_visible(rect) {
            let hover =
                if self.is_enabled { crate::layout::row::hover_amount(ui, &response) } else { 0.0 };
            let is_held = self.is_enabled && response.is_pointer_button_down_on();
            let fill = if is_on || is_held { white(0.16) } else { white(0.10 * hover) };
            ui.painter().rect_filled(rect, radius, fill);
            let resting = self.ink.unwrap_or(PALETTE.text_control);
            let ink =
                if self.ink.is_some() { resting } else { mix(resting, Color32::WHITE, hover) };
            let ink = if self.is_enabled { ink } else { ink.gamma_multiply(0.5) };
            icons::paint(ui.painter(), self.icon, rect.center(), icon_size, ink);
            crate::focus::ring_inside(ui, &response, rect, radius);
        }
        match self.tooltip {
            Some(tooltip) => response.on_hover_text(tooltip),
            None => response,
        }
    }
}

/// The play disc (module doc): `icon` (play, pause or replay) read as `name`, with `tooltip`.
pub fn play_disc(ui: &mut Ui, icon: Icon, name: &str, tooltip: &str) -> Response {
    let size = vec2(full::BUTTON_LARGE, full::BUTTON_LARGE);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            PALETTE.inverse_edge
        } else {
            mix(PALETTE.inverse, Color32::WHITE, crate::layout::row::hover_amount(ui, &response))
        };
        ui.painter().circle_filled(rect.center(), rect.width() / 2.0, fill);
        icons::paint(
            ui.painter(),
            icon,
            rect.center(),
            full::BUTTON_LARGE_ICON,
            PALETTE.on_inverse,
        );
        crate::focus::ring_round(ui, &response, rect);
    }
    response.on_hover_text(tooltip)
}

/// A text button's look (module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
}

/// A text button's height: the rows' 40 or the trim bar's 36.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Height {
    Normal,
    Small,
}

/// A text button (module doc) showing `words`, `width` wide or as wide as its words; `tooltip`
/// names its key.
pub fn text_button(
    ui: &mut Ui,
    words: &str,
    (kind, height): (Kind, Height),
    (width, tooltip): (Option<f32>, Option<&str>),
) -> Response {
    let (high, pad, radius) = match height {
        Height::Normal => (full::TEXT_BUTTON, full::TEXT_BUTTON_PAD, full::BUTTON_RADIUS),
        Height::Small => {
            (full::TEXT_BUTTON_SMALL, full::TEXT_BUTTON_SMALL_PAD, full::BUTTON_BAR_RADIUS)
        }
    };
    let ink = match kind {
        Kind::Primary => PALETTE.on_inverse,
        Kind::Secondary => PALETTE.text_control,
    };
    let galley = text::line(ui, words, full::BUTTON_WORDS.font(), ink, f32::INFINITY);
    let wide = width.unwrap_or(galley.size().x + 2.0 * pad);
    let (rect, response) = ui.allocate_exact_size(vec2(wide, high), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words));
    if ui.is_rect_visible(rect) {
        let hover = crate::layout::row::hover_amount(ui, &response);
        let (fill, edge) = match kind {
            Kind::Primary => (mix(PALETTE.inverse, Color32::WHITE, hover), Stroke::NONE),
            Kind::Secondary => (white(0.08 + 0.06 * hover), Stroke::new(1.0, white(0.12))),
        };
        ui.painter().rect(rect, radius, fill, edge, StrokeKind::Inside);
        let at = rect.center() - galley.size() / 2.0;
        ui.painter().galley(at, galley, ink);
        crate::focus::ring_inside(ui, &response, rect, radius);
    }
    match tooltip {
        Some(tooltip) => response.on_hover_text(tooltip),
        None => response,
    }
}

/// A segment's words (13/600).
fn segment_font() -> egui::FontId {
    full::BUTTON_WORDS.role.font_at(13.0)
}

/// The width of the segment of `label`: its words with 10 at either side, at least 52.
fn segment_width(ui: &Ui, label: &str) -> f32 {
    let galley = text::line(ui, label, segment_font(), PALETTE.text_tint, f32::INFINITY);
    (galley.size().x + 2.0 * full::SPEED_PAD).max(full::SPEED_LEAST)
}

/// The room between two segments.
const SEGMENT_GAP: f32 = 2.0;

/// The width of [`speeds`] of `labels`.
pub fn speeds_width(ui: &Ui, labels: &[&str]) -> f32 {
    let inner = (full::SPEEDS - full::SPEED_ITEM) / 2.0;
    let gaps = labels.len().saturating_sub(1);
    let segments: f32 = labels.iter().map(|label| segment_width(ui, label)).sum();
    segments + SEGMENT_GAP * f32::from(u8::try_from(gaps).unwrap_or(u8::MAX)) + 2.0 * inner
}

/// The speeds (module doc): `labels` as segments, `selected` the chosen one (none past the end).
/// The index of a segment the user chose this frame.
pub fn speeds(ui: &mut Ui, labels: &[&str], selected: usize) -> Option<usize> {
    let inner = (full::SPEEDS - full::SPEED_ITEM) / 2.0;
    let size = vec2(speeds_width(ui, labels), full::SPEEDS);
    let (ground, _) = ui.allocate_exact_size(size, Sense::hover());
    let ring = Stroke::new(1.0, white(0.08));
    ui.painter().rect(ground, full::BUTTON_RADIUS, white(0.08), ring, StrokeKind::Inside);
    let mut chosen = None;
    let mut left = ground.left() + inner;
    for (index, label) in labels.iter().enumerate() {
        let width = segment_width(ui, label);
        let rect =
            Rect::from_min_size(pos2(left, ground.top() + inner), vec2(width, full::SPEED_ITEM));
        left += width + SEGMENT_GAP;
        let response =
            ui.interact(rect, ui.make_persistent_id(("picture speed", index)), Sense::click());
        let is_chosen = index == selected;
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_chosen, *label));
        if response.clicked() && !is_chosen {
            chosen = Some(index);
        }
        let hover = crate::layout::row::hover_amount(ui, &response);
        let (fill, ink) = if is_chosen {
            (PALETTE.inverse, PALETTE.on_inverse)
        } else {
            (white(0.08 * hover), mix(PALETTE.text_tint, Color32::WHITE, hover))
        };
        ui.painter().rect_filled(rect, full::SPEED_RADIUS, fill);
        let galley = text::line(ui, label, segment_font(), ink, f32::INFINITY);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        crate::focus::ring_inside(ui, &response, rect, full::SPEED_RADIUS);
    }
    chosen
}
