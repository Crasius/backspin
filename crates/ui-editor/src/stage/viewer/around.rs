//! What the Viewer stands on and beside (`layout::Places::overlay`): the scrim over the library,
//! the card's ground, the chevrons to the previous and the next clip, and the key hint line under
//! the card.
//!
//! - **The scrim** takes the pointer from the library under it: a click on it closes the Viewer
//!   as Escape and the panel's Close do, unless a popup was open, whose click outside only closes
//!   the popup. The card and the details card take their own clicks first, so a click on their
//!   ground closes nothing.
//! - **The chevrons** stand in the scrim, centred on the card, in the scrim's ink: one click to
//!   the clip before or after in the library's order (Left, Right). Each tooltip names the clip
//!   it opens and its key, which is also its spoken name; at either end of the library the
//!   chevron stays, dimmed and disabled, and says why.
//! - **The hint line** shows navigation, playback and cut keys below the player.

use bsp_i18n::t;
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::layers::ShapeIdx;
use egui::{
    Id, Popup, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::TextWeight;
use ui_theme::theme::tokens::{self, TypeRole, viewer};
use ui_theme::theme::{self, icons, style};
use ui_widgets::controls::chips;

use super::super::Stage;
use super::super::act::Intent;
use super::super::layout::Places;
use crate::logic::keys::Command;
use crate::logic::words::Step;

/// The hint line's parts: words, and key caps named by their key's words (`key_face`).
fn hints(editing: bool) -> [Hint; 10] {
    [
        Hint::Key("Left"),
        Hint::Key("Right"),
        Hint::Words(t!("hint.switch"), true),
        Hint::Key(t!("keys.space")),
        Hint::Words(t!("hint.play"), true),
        Hint::Key("I"),
        Hint::Key("O"),
        Hint::Words(t!("hint.ends"), true),
        Hint::Key("Esc"),
        Hint::Words(if editing { t!("hint.back") } else { t!("hint.back_to_clips") }, false),
    ]
}

/// Between the hint's parts (our own: about a space of its words).
/// The room after a hint: the width of these spaces.
const BETWEEN: &str = "     ";
const HINT_GAP: f32 = tokens::SPACE_XS + 1.0;
/// A chevron's hover and press shades of the scrim's ink (our own).
const CHEVRON_HOVER: f32 = 0.12;
const CHEVRON_PRESS: f32 = 0.2;
/// A disabled chevron's ink.
const CHEVRON_DISABLED: f32 = 0.35;

#[derive(Clone, Copy)]
enum Hint {
    /// Words, and whether the next key keeps [`BETWEEN`] to them.
    Words(&'static str, bool),
    Key(&'static str),
}

/// The scrim over `rect` and its click (module doc).
pub(super) fn scrim(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect) {
    ui.painter().rect_filled(rect, 0, theme::palette(ui.ctx()).viewer_scrim);
    let popup_was_open = Popup::is_any_open(ui.ctx());
    let scrim = ui.interact(rect, ui.scope_id().with("viewer scrim"), Sense::click());
    if scrim.clicked() && !popup_was_open {
        stage.intents.push(Intent::Back);
    }
}

/// The card's and the details card's grounds, which keep their clicks.
pub(super) fn cards(ui: &Ui, places: &Places) {
    for (rect, id) in [(places.around.card, "viewer card"), (places.aside, "viewer panel")] {
        ui.painter().extend(card(ui, rect));
        ui.interact(rect, ui.scope_id().with(id), Sense::click());
    }
}

fn card(ui: &Ui, rect: Rect) -> [Shape; 2] {
    let palette = theme::palette(ui.ctx());
    let shadow = style::popup_shadow(&palette);
    let (radius, edge) = (viewer::CARD_RADIUS, Stroke::new(1.0, palette.line));
    let ground = RectShape::new(rect, radius, palette.panel, edge, StrokeKind::Outside);
    [shadow.as_shape(rect, radius).into(), ground.into()]
}

/// The ground of what add-ons have around or instead of the player. It keeps the clicks at once
/// and is painted, under all of it, once it is known what is there.
pub(super) struct Ground([ShapeIdx; 2]);

impl Ground {
    pub fn new(ui: &Ui, rect: Rect) -> Self {
        ui.interact(rect, ui.scope_id().with("viewer ground"), Sense::click());
        Self([Shape::Noop, Shape::Noop].map(|shape| ui.painter().add(shape)))
    }

    pub fn paint(self, ui: &Ui, rect: Rect) {
        for (at, shape) in self.0.into_iter().zip(card(ui, rect)) {
            ui.painter().set(at, shape);
        }
    }
}

/// The ground of the picture.
pub(super) fn frame(ui: &Ui, rect: Rect) {
    let palette = theme::palette(ui.ctx());
    let edge = Stroke::new(1.0, palette.line);
    ui.painter().rect(rect, tokens::RADIUS_MEDIUM, palette.frame, edge, StrokeKind::Inside);
}

/// The chevron to `step`'s clip in `rect` (module doc).
pub(super) fn chevron(ui: &mut Ui, stage: &mut Stage<'_>, rect: Rect, step: Step) {
    let tip = stage.session.neighbour_tips[step.slot()].clone();
    let has = stage.session.neighbours[step.slot()].is_some();
    let icon = match step {
        Step::Previous => icons::CARET_LEFT,
        Step::Next => icons::CARET_RIGHT,
    };
    // The same whoever draws the player around it.
    let id = Id::unique(("viewer chevron", step.slot()));
    let response = ui.interact(rect, id, if has { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, has, &tip));
    paint_chevron(ui, &response, rect, (icon, has));
    if has {
        if response.on_hover_text(tip).clicked() {
            let command = match step {
                Step::Previous => Command::Previous,
                Step::Next => Command::Next,
            };
            stage.intents.push(Intent::Command(command));
        }
    } else {
        response.on_hover_text(tip);
    }
}

fn paint_chevron(ui: &Ui, response: &Response, rect: Rect, (icon, has): (icons::Icon, bool)) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let ink = palette.on_scrim;
    let shade = if !has {
        0.0
    } else if response.is_pointer_button_down_on() {
        CHEVRON_PRESS
    } else if response.hovered() {
        CHEVRON_HOVER
    } else {
        0.0
    };
    if shade > 0.0 {
        ui.painter().rect_filled(rect, tokens::RADIUS_LARGE, ink.gamma_multiply(shade));
    }
    let ink = if has { ink } else { ink.gamma_multiply(CHEVRON_DISABLED) };
    ui_widgets::glyph::paint(ui, icon, rect.center(), viewer::CHEVRON_ICON, ink);
    ui_widgets::focus::ring_inside(ui, response, rect, tokens::RADIUS_LARGE);
}

/// The key hint line in `rect`, centred (module doc); nothing in a narrow window.
pub(super) fn hint(ui: &mut Ui, rect: Rect, editing: bool) {
    if !rect.is_positive() {
        return;
    }
    let palette = theme::palette(ui.ctx());
    let ink = palette.on_scrim;
    let font = TypeRole::Small.font();
    let parts = hints(editing);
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
    let said = if editing { t!("hint.said_editing") } else { t!("hint.said") };
    let response = ui.interact(rect, ui.scope_id().with("viewer hint"), Sense::hover());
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
fn key_cap(ui: &Ui, key: &str, left_center: egui::Pos2, width: f32) {
    let ink = theme::palette(ui.ctx()).on_scrim;
    let size = vec2(width, tokens::KEY_HINT_HEIGHT + 2.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - size.y / 2.0), size);
    let edge = Stroke::new(1.0, ink.gamma_multiply(0.6));
    ui.painter().rect_stroke(rect, tokens::RADIUS_TILE, edge, StrokeKind::Inside);
    let font = egui::FontId::new(TypeRole::Key.size(), theme::fonts::family(TextWeight::Regular));
    ui_widgets::controls::key_face::paint(ui, key, &font, ink, rect.center());
}
