//! What a view says and shows without a control: texts, icons, pictures and chips.

use std::borrow::Cow;
use std::sync::Arc;

use backspin_contract::view::{Kind, Node, Picture, TextStyle};
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::{Align, Color32, Galley, Rect, Response, Ui, Vec2, WidgetInfo, pos2, vec2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{Palette, motion};
use ui_widgets::controls::chips;
use ui_widgets::markers::{self, Mark};

use crate::look;
use crate::painter::Drawer;
use crate::parts::Shown;

/// The width below which a text is not cut further.
pub(crate) const LEAST: f32 = 64.0;
/// A picture's side where the view gives none.
const PICTURE: f32 = 40.0;
/// Up to this side a picture has the small corners.
const SMALL_PICTURE: f32 = 32.0;

/// The words of a text, and those the app says itself.
fn said<'n>(d: &Drawer<'_, '_>, node: &'n Node) -> Option<(Cow<'n, str>, TextStyle)> {
    match &node.kind {
        Kind::Text { text, style } => Some((Cow::Borrowed(text), *style)),
        Kind::ShownCount => Some((Cow::Owned(d.painter.parts.shown_count()), TextStyle::Body)),
        _ => None,
    }
}

fn galley(
    ui: &Ui,
    palette: &Palette,
    (text, style): (&str, TextStyle),
    node: &Node,
    (width, align): (f32, Align),
) -> (Arc<Galley>, Color32) {
    let (font, ink) = look::text(style, &node.look, palette);
    let galley = if look::is_one_line(style, &node.look) {
        text::line(ui, text, font, ink, width)
    } else {
        text::wrapped(ui, text, (font, ink), (width, usize::MAX, align))
    };
    (galley, ink)
}

pub(crate) fn wide(d: &Drawer<'_, '_>, ui: &Ui, node: &Node) -> f32 {
    if let Some((text, style)) = said(d, node) {
        let room = (f32::INFINITY, Align::LEFT);
        return galley(ui, &d.palette, (&text, style), node, room).0.size().x;
    }
    match &node.kind {
        Kind::Chip { text, icon } => chip(node, text, icon.as_ref()).size(ui).x,
        Kind::Picture(picture) => picture_size(node, picture, f32::INFINITY).x,
        _ => node.look.height.unwrap_or(tokens::ICON),
    }
}

pub(crate) fn high(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, width: f32) -> f32 {
    if let Some((text, style)) = said(d, node) {
        return galley(ui, &d.palette, (&text, style), node, (width, Align::LEFT)).0.size().y;
    }
    match &node.kind {
        Kind::Chip { text, icon } => chip(node, text, icon.as_ref()).size(ui).y,
        Kind::Picture(picture) => picture_size(node, picture, width).y,
        _ => node.look.width.unwrap_or(tokens::ICON),
    }
}

/// The size of a one-line text and how far below its top its baseline is.
pub(crate) fn baseline(d: &Drawer<'_, '_>, ui: &Ui, node: &Node, width: f32) -> Option<(f32, f32)> {
    let (words, style) = said(d, node)?;
    let (galley, _) = galley(ui, &d.palette, (&words, style), node, (width, Align::LEFT));
    (galley.rows.len() == 1).then(|| (look::role(style).size(), text::baseline(&galley)))
}

/// Whether a picture takes the whole width it can get: a clip's, when the view gives it no size.
pub(crate) fn is_wide_picture(node: &Node, picture: &Picture) -> bool {
    matches!(picture, Picture::Clip(_) | Picture::ClipAt { .. })
        && node.look.width.is_none()
        && node.look.height.is_none()
}

/// Draws the node in `rect`; `owner` is the control it is part of, when it can be clicked itself.
pub(crate) fn draw(
    d: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    node: &Node,
    rect: Rect,
    owner: Option<&Response>,
) {
    if let Some((text, style)) = said(d, node) {
        return draw_text(d, ui, node, (&text, style), (rect, owner));
    }
    match &node.kind {
        Kind::Chip { text, icon } => {
            chip(node, text, icon.as_ref()).show(ui);
            let is_lit = owner.is_some_and(egui::Response::hovered);
            if node.look.is_selected || is_lit {
                let edge = egui::Stroke::new(1.0, d.palette.edge_strong);
                let inside = egui::StrokeKind::Inside;
                ui.painter().rect_stroke(rect, tokens::RADIUS_PILL, edge, inside);
            }
        }
        Kind::Picture(picture) => draw_picture(d, ui, node, picture, rect),
        Kind::Icon(icon) => {
            let is_muted = node.look.is_muted;
            let plain = if is_muted { d.palette.text_secondary } else { d.palette.text_control };
            let toned = look::tone(node.look.tone, &d.palette);
            let (at, size) = (rect.center(), rect.width().min(rect.height()));
            // The sign of a clip's moment, as the filmstrip has it.
            if let Some(mark) = Mark::of_icon(&icon.0) {
                let ink = toned.unwrap_or(markers::color(mark, &d.palette));
                markers::paint(ui.painter(), at, size, mark, ink);
            } else {
                ui_widgets::glyph::paint(ui, look::icon(icon), at, size, toned.unwrap_or(plain));
            }
            if owner.is_none() && !node.look.hint.is_empty() {
                name(ui, rect, Role::Image, &node.look.hint);
            }
        }
        _ => {}
    }
}

/// Names `rect` for screen readers.
pub(crate) fn name(ui: &Ui, rect: Rect, role: Role, words: &str) -> Response {
    let response = ui.interact(rect, ui.scope_id().with("name"), egui::Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(role, ui.is_enabled(), words));
    response
}

fn draw_text(
    d: &Drawer<'_, '_>,
    ui: &Ui,
    node: &Node,
    (words, style): (&str, TextStyle),
    (rect, owner): (Rect, Option<&Response>),
) {
    let align = if d.is_centred { Align::Center } else { Align::LEFT };
    let (galley, ink) = galley(ui, &d.palette, (words, style), node, (rect.width(), align));
    let is_heading = matches!(style, TextStyle::Title | TextStyle::Lead | TextStyle::Heading);
    let role = if is_heading { Role::Heading } else { Role::Label };
    // A text that is a control itself has said its words already.
    let response = owner.cloned().unwrap_or_else(|| name(ui, rect, role, words));
    if galley.elided {
        response.on_hover_text(words);
    }
    if ui.is_rect_visible(rect) {
        let left = if !d.is_centred {
            rect.left()
        } else if look::is_one_line(style, &node.look) {
            rect.center().x - galley.size().x / 2.0
        } else {
            rect.center().x
        };
        // In a room higher than it, a list's row, it stands in the middle.
        let top = rect.top() + ((rect.height() - galley.size().y) / 2.0).max(0.0).floor();
        ui.painter().galley(pos2(left, top), galley, ink);
    }
}

fn chip<'a>(
    node: &Node,
    text: &'a str,
    icon: Option<&backspin_contract::view::Icon>,
) -> chips::Word<'a> {
    chips::Word { text, icon: icon.map(look::icon), tone: look::chip_tone(node.look.tone) }
}

/// The size of a picture whose view gives none or one side: a clip's is 16 by 9, every other one
/// square.
fn picture_size(node: &Node, picture: &Picture, room: f32) -> Vec2 {
    let ratio = match picture {
        Picture::Clip(_) | Picture::ClipAt { .. } => 16.0 / 9.0,
        Picture::Asset(_) | Picture::Kept(_) | Picture::Game(_) | Picture::Letters(_) => 1.0,
    };
    let size = match (node.look.width, node.look.height) {
        (Some(width), Some(height)) => vec2(width, height),
        (Some(width), None) => vec2(width, width / ratio),
        (None, Some(height)) => vec2(height * ratio, height),
        (None, None) if ratio > 1.0 && room.is_finite() => vec2(room, (room / ratio).floor()),
        (None, None) if ratio > 1.0 => vec2(4.0 * PICTURE, 4.0 * PICTURE / ratio),
        (None, None) => Vec2::splat(PICTURE),
    };
    if size.x > room { size * (room / size.x) } else { size }
}

/// The picture, cut to its rect. While it is on its way its place is a quiet surface, into which
/// it fades; where there is none, the first letters of its name stand.
fn draw_picture(d: &mut Drawer<'_, '_>, ui: &Ui, node: &Node, picture: &Picture, rect: Rect) {
    let hint = match picture {
        Picture::Letters(name) if node.look.hint.is_empty() => name,
        _ => &node.look.hint,
    };
    if !hint.is_empty() {
        name(ui, rect, Role::Image, hint);
    }
    if !ui.is_rect_visible(rect) {
        return;
    }
    let (shown, letters) = match picture {
        Picture::Letters(name) => (Shown::Missing, name),
        _ => (d.painter.pictures.picture(ui.ctx(), &d.added.addon, picture, rect.size()), hint),
    };
    paint_picture(ui, (rect, node.look.is_round), shown, letters, &d.palette);
}

/// Paints a picture as every view shows one ([`draw_picture`]).
pub(crate) fn paint_picture(
    ui: &Ui,
    (rect, is_round): (Rect, bool),
    shown: Shown,
    name: &str,
    palette: &Palette,
) {
    let radius = if is_round {
        tokens::RADIUS_PILL
    } else if rect.height() <= SMALL_PICTURE {
        tokens::RADIUS_TILE
    } else {
        tokens::RADIUS_CONTROL
    };
    let id = ui.scope_id().with("picture shown");
    let is_ready = matches!(shown, Shown::Ready(..));
    let strength = motion::fade(ui.ctx(), id, is_ready, motion::FAST);
    if strength < 1.0 || !is_ready {
        ui.painter().rect_filled(rect, radius, palette.raise);
    }
    match shown {
        Shown::Ready(texture, size) => {
            let tint = Color32::WHITE.gamma_multiply(strength);
            let shape =
                RectShape::filled(rect, radius, tint).with_texture(texture, cut(size, rect));
            ui.painter().add(shape);
        }
        Shown::Loading => {}
        Shown::Missing => {
            let letters = initials(name);
            let role =
                if rect.height() < tokens::ROW_CONTROL { TypeRole::Key } else { TypeRole::Chip };
            let ink = palette.text_secondary;
            let galley = text::line(ui, &letters, role.font(), ink, rect.width());
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        }
    }
}

/// The part of a picture `size` large that fills `rect` without stretching it.
fn cut(size: Vec2, rect: Rect) -> Rect {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if size.x <= 0.0 || size.y <= 0.0 {
        return whole;
    }
    let (own, wanted) = (size.x / size.y, rect.width() / rect.height());
    let part = if own > wanted { vec2(wanted / own, 1.0) } else { vec2(1.0, own / wanted) };
    Rect::from_center_size(whole.center(), part)
}

/// The first letters of the first two words of `name`.
fn initials(name: &str) -> String {
    let letters = name.split_whitespace().filter_map(|word| word.chars().next());
    letters.filter(|letter| letter.is_alphanumeric()).take(2).flat_map(char::to_uppercase).collect()
}
