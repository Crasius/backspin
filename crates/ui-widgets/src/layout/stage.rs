//! What stands over the app like the clip viewer: a scrim, cards clear of the window's head, an arrow
//! at each side and the line of keys below them. The viewer and the stage of an add-on are this frame.
//!
//! - **The scrim** takes the pointer from what is under it. A click on it closes, unless a popup was
//!   open, whose click outside only closes the popup. A card takes its own clicks first, so one on its
//!   ground closes nothing.
//! - **The arrows** stand in the scrim's ink. One that leads nowhere stays, dimmed, and says why.
//! - **The line of keys** is left out where it has no room.
//! - **In a narrow window** what is around the cards takes less ([`Margins`]).

use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::layers::ShapeIdx;
use egui::{
    FontId, Id, Popup, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::TextWeight;
use ui_theme::theme::tokens::{self, TypeRole, viewer};
use ui_theme::theme::{self, icons, style};

use crate::controls::{chips, key_face};

/// The room after words that a key follows: the width of these spaces.
const BETWEEN: &str = "     ";
const HINT_GAP: f32 = tokens::SPACE_XS + 1.0;
/// An arrow's hover and press shades of the scrim's ink (our own).
const ARROW_HOVER: f32 = 0.12;
const ARROW_PRESS: f32 = 0.2;
/// The ink of one that leads nowhere.
const ARROW_DISABLED: f32 = 0.35;

/// What the frame keeps free around its cards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub is_wide: bool,
    /// Beside a card, for an arrow.
    pub gutter: f32,
    /// Below the window's head.
    pub inset: f32,
    /// At the end of the window where no arrow stands.
    pub edge: f32,
}

impl Margins {
    pub fn of(window: Rect) -> Self {
        let is_wide = window.width() >= viewer::COMPACT_FROM;
        let (gutter, inset, edge) = if is_wide {
            (viewer::LANE, viewer::INSET, tokens::SPACE_L)
        } else {
            (viewer::COMPACT_LANE, viewer::COMPACT_INSET, tokens::SPACE_S)
        };
        Self { is_wide, gutter, inset, edge }
    }

    /// The room of the cards in `window`, over the line of keys.
    pub fn room(self, window: Rect) -> Rect {
        Rect::from_min_max(
            pos2(window.left() + self.gutter, window.top() + tokens::HEADER_HEIGHT + self.inset),
            pos2(window.right() - self.edge, window.bottom() - viewer::HINT - tokens::SPACE_S),
        )
    }

    /// An arrow with its middle at `at`.
    pub fn arrow(self, at: Pos2) -> Rect {
        let side = viewer::CHEVRON.min(self.gutter - tokens::SPACE_XS);
        Rect::from_center_size(at, vec2(side, side))
    }
}

/// The scrim over `rect`; whether the user clicked on it to close what stands there.
pub fn scrim(ui: &Ui, rect: Rect, id: Id) -> bool {
    ui.painter().rect_filled(rect, 0, theme::palette(ui.ctx()).viewer_scrim);
    let popup_was_open = Popup::is_any_open(ui.ctx());
    ui.interact(rect, id, Sense::click()).clicked() && !popup_was_open
}

/// A card's ground in `rect`, which keeps its clicks.
pub fn card(ui: &Ui, rect: Rect, id: Id) {
    ground(ui, rect);
    ui.interact(rect, id, Sense::click());
}

/// The same for whoever answers the clicks on it.
pub fn ground(ui: &Ui, rect: Rect) {
    ui.painter().extend(shapes(ui, rect));
}

fn shapes(ui: &Ui, rect: Rect) -> [Shape; 2] {
    let palette = theme::palette(ui.ctx());
    let shadow = style::popup_shadow(&palette);
    let (radius, edge) = (viewer::CARD_RADIUS, Stroke::new(1.0, palette.line));
    let ground = RectShape::new(rect, radius, palette.panel, edge, StrokeKind::Outside);
    [shadow.as_shape(rect, radius).into(), ground.into()]
}

/// The ground of a card of which nobody knows yet how large it becomes. It keeps the clicks at once and
/// is painted, under all that stands on it, once that is known.
pub struct Ground([ShapeIdx; 2]);

impl Ground {
    pub fn new(ui: &Ui, rect: Rect, id: Id) -> Self {
        ui.interact(rect, id, Sense::click());
        Self([Shape::Noop, Shape::Noop].map(|shape| ui.painter().add(shape)))
    }

    pub fn paint(self, ui: &Ui, rect: Rect) {
        for (at, shape) in self.0.into_iter().zip(shapes(ui, rect)) {
            ui.painter().set(at, shape);
        }
    }
}

/// Which way an arrow leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Previous,
    Next,
}

/// The arrow in `rect` with its words: where it leads, or, where `leads` is false, why nowhere.
/// Whether the user clicked it.
pub fn arrow(ui: &Ui, rect: Rect, id: Id, (way, words, leads): (Way, &str, bool)) -> bool {
    let sense = if leads { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, leads, words));
    let icon = match way {
        Way::Previous => icons::CARET_LEFT,
        Way::Next => icons::CARET_RIGHT,
    };
    paint_arrow(ui, &response, rect, (icon, leads));
    response.on_hover_text(words).clicked() && leads
}

fn paint_arrow(ui: &Ui, response: &Response, rect: Rect, (icon, leads): (icons::Icon, bool)) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ink = theme::palette(ui.ctx()).on_scrim;
    let shade = if !leads {
        0.0
    } else if response.is_pointer_button_down_on() {
        ARROW_PRESS
    } else if response.hovered() {
        ARROW_HOVER
    } else {
        0.0
    };
    if shade > 0.0 {
        ui.painter().rect_filled(rect, tokens::RADIUS_LARGE, ink.gamma_multiply(shade));
    }
    let ink = if leads { ink } else { ink.gamma_multiply(ARROW_DISABLED) };
    crate::glyph::paint(ui, icon, rect.center(), viewer::CHEVRON_ICON, ink);
    crate::focus::ring_inside(ui, response, rect, tokens::RADIUS_LARGE);
}

/// A part of the line of keys.
#[derive(Clone, Copy, Debug)]
pub enum Hint<'a> {
    /// What the keys before it do; whether another key follows.
    Words(&'a str, bool),
    /// A key, by its words ([`key_face`]).
    Key(&'a str),
}

/// The line of keys in the middle of `rect`, which `said` says for a screen reader; nothing where it
/// has no room.
pub fn hints(ui: &Ui, rect: Rect, id: Id, (parts, said): (&[Hint<'_>], &str)) {
    if !rect.is_positive() {
        return;
    }
    let ink = theme::palette(ui.ctx()).on_scrim;
    let font = TypeRole::Small.font();
    let wide = |words: &str| text::line(ui, words, font.clone(), ink, f32::INFINITY).size().x;
    let widths: Vec<f32> = parts
        .iter()
        .map(|part| match part {
            Hint::Words(words, is_followed) => {
                wide(words) + if *is_followed { wide(BETWEEN) } else { 0.0 }
            }
            Hint::Key(key) => chips::key_hint_width(ui, key, TextWeight::Regular),
        })
        .collect();
    let whole = widths.iter().map(|width| width + HINT_GAP).sum::<f32>() - HINT_GAP;
    if whole > rect.width() {
        return;
    }
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
    let mut left = rect.center().x - whole / 2.0;
    let middle = rect.center().y;
    for (part, width) in parts.iter().zip(widths) {
        match part {
            Hint::Words(words, _) => {
                let galley = text::line(ui, words, font.clone(), ink, f32::INFINITY);
                let top = middle - galley.size().y / 2.0;
                ui.painter().galley(pos2(left, top), galley, ink);
            }
            Hint::Key(key) => key_cap(ui, key, pos2(left, middle), width),
        }
        left += width + HINT_GAP;
    }
}

/// A key cap in the scrim's ink, `width` wide, its left edge and centre at `left_center`.
fn key_cap(ui: &Ui, key: &str, left_center: Pos2, width: f32) {
    let ink = theme::palette(ui.ctx()).on_scrim;
    let size = vec2(width, tokens::KEY_HINT_HEIGHT + 2.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - size.y / 2.0), size);
    let edge = Stroke::new(1.0, ink.gamma_multiply(0.6));
    ui.painter().rect_stroke(rect, tokens::RADIUS_TILE, edge, StrokeKind::Inside);
    let font = FontId::new(TypeRole::Key.size(), theme::fonts::family(TextWeight::Regular));
    key_face::paint(ui, key, &font, ink, rect.center());
}
