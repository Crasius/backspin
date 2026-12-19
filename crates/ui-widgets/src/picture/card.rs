//! The cards on the picture: popups, previews, the menu and the keys sheet stand on a card in the
//! panel fill inside a 1 px ring, with a deep shadow ([`paint`]); a popup's head row ([`head`]);
//! the menu's items ([`menu_item`]); and the key caps of the menu and the sheet ([`key_cap`],
//! `.kc`: 22 high, the raise fill inside the strong line, 12/600 words, the arrow keys drawn as the
//! app's arrows by the key face).

use egui::accesskit::Role;
use egui::epaint::Shadow;
use egui::{
    Color32, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::fonts::{self, TextWeight};
use ui_theme::theme::tokens::{self, TypeRole, full};

use super::{PALETTE, black};
use crate::controls::key_face;

/// A key cap's height, least width, padding and corners (`.kc`).
const CAP_HEIGHT: f32 = 22.0;
const CAP_LEAST: f32 = 24.0;
const CAP_PAD: f32 = 6.0;
const CAP_RADIUS: u8 = 5;
/// The room between two caps of one row.
pub const CAP_GAP: f32 = 6.0;

/// A card's look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub radius: u8,
    pub fill: Color32,
    pub ring: Color32,
    /// The shadow's drop, blur and darkness.
    pub shadow: (u8, u8, f32),
}

/// A popup or a preview (`.pop`, `.peek`: the panel fill, the edge ring, `0 20px 48px` at 55 %).
pub const POPUP: Look = Look {
    radius: full::POPUP_RADIUS,
    fill: PALETTE.panel,
    ring: PALETTE.edge,
    shadow: (20, 48, 0.55),
};
/// The More menu (`.menu`: the control fill, 10 px corners).
pub const MENU: Look = Look {
    radius: tokens::RADIUS_MEDIUM,
    fill: PALETTE.control,
    ring: PALETTE.edge,
    shadow: (20, 48, 0.55),
};
/// The keys sheet (`.sheet`: the line ring, `0 32px 80px` at 60 %).
pub const SHEET: Look = Look {
    radius: full::SHEET_RADIUS,
    fill: PALETTE.panel,
    ring: PALETTE.line,
    shadow: (32, 80, 0.6),
};

/// Paints a card of `look` whose outer edge is `rect`.
pub fn paint(painter: &Painter, rect: Rect, look: Look) {
    let (drop, blur, darkness) = look.shadow;
    let frame = egui::Frame::new()
        .fill(look.fill)
        .stroke(Stroke::new(1.0, look.ring))
        .corner_radius(look.radius)
        .shadow(Shadow {
            offset: [0, i8::try_from(drop).unwrap_or(i8::MAX)],
            blur,
            spread: 0,
            color: black(darkness),
        });
    painter.add(frame.paint(rect.shrink(1.0)));
}

/// A popup's head row in `rect` (`.pop-h`: 32 high, 8 inside, the title in 13/600 secondary
/// words, the hint at the right in faint 500), read as the popup's heading and its hint.
pub fn head(ui: &Ui, rect: Rect, title: &str, hint: &str) {
    let inner = rect.shrink2(vec2(full::POPUP_PAD, 0.0));
    let title_galley =
        text::line(ui, title, TypeRole::Group.font(), PALETTE.text_secondary, inner.width());
    let y = |height: f32| inner.center().y - height / 2.0;
    let hint_room = (inner.width() - title_galley.size().x - full::POPUP_PAD).max(0.0);
    let hint_galley =
        text::line(ui, hint, TypeRole::Control.font_at(13.0), PALETTE.text_faint, hint_room);
    let title_at = pos2(inner.left(), y(title_galley.size().y));
    let hint_at = pos2(inner.right() - hint_galley.size().x, y(hint_galley.size().y));
    for (at, size, role, words) in [
        (title_at, title_galley.size(), Role::Heading, title),
        (hint_at, hint_galley.size(), Role::Label, hint),
    ] {
        let id = ui.make_persistent_id(("picture card head", words));
        let response = ui.interact(Rect::from_min_size(at, size), id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(role, true, words));
    }
    ui.painter().galley(title_at, title_galley, PALETTE.text_secondary);
    ui.painter().galley(hint_at, hint_galley, PALETTE.text_faint);
}

/// A menu item in `rect` (`.mi`: 36 high, 10 inside, 6 px corners, 14 px words, the raise fill
/// under the pointer): `words`, its key's cap at the right, in the error red when `is_danger`.
pub fn menu_item(
    ui: &mut Ui,
    rect: Rect,
    words: &str,
    (key, is_danger): (Option<&str>, bool),
) -> Response {
    let response =
        ui.interact(rect, ui.make_persistent_id(("picture menu item", words)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::MenuItem, true, words));
    let hover = crate::layout::row::hover_amount(ui, &response);
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, PALETTE.raise.gamma_multiply(hover));
    let ink = if is_danger { PALETTE.error } else { PALETTE.text_control };
    let inner = rect.shrink2(vec2(10.0, 0.0));
    let galley = text::line(ui, words, TypeRole::Field.font(), ink, inner.width());
    ui.painter().galley(pos2(inner.left(), inner.center().y - galley.size().y / 2.0), galley, ink);
    if let Some(key) = key {
        key_cap(ui, key, pos2(inner.right(), inner.center().y));
    }
    crate::focus::ring_inside(ui, &response, rect, tokens::RADIUS_SMALL);
    response
}

/// A key cap's words (12/600).
fn cap_font() -> egui::FontId {
    egui::FontId::new(12.0, fonts::proportional_figures(TextWeight::Semibold))
}

/// The width of the cap of `key`.
pub fn cap_width(ui: &Ui, key: &str) -> f32 {
    (key_face::width(ui, key, &cap_font()) + 2.0 * CAP_PAD).max(CAP_LEAST)
}

/// Paints the cap of `key` with its right edge's middle at `right_center`; its rect.
pub fn key_cap(ui: &Ui, key: &str, right_center: Pos2) -> Rect {
    let width = cap_width(ui, key);
    let rect = Rect::from_min_size(
        pos2(right_center.x - width, right_center.y - CAP_HEIGHT / 2.0),
        vec2(width, CAP_HEIGHT),
    );
    let edge = Stroke::new(1.0, PALETTE.line_strong);
    ui.painter().rect(rect, CAP_RADIUS, PALETTE.raise, edge, StrokeKind::Inside);
    key_face::paint(ui, key, &cap_font(), PALETTE.text_control, rect.center());
    rect
}
