//! The preview over the strip: the frame under the pointer with its time and moment.
//!
//! - [`preview_popup`] (the Viewer and Trim): the 256 by 144 frame with its time and moment below
//!   it, on a panel with the edge colour's border, centred on its position and kept inside the
//!   window.
//! - [`preview_card`] (the full-screen player's `.pv`): a 384 wide card, 6 inside, with 12 px
//!   corners, the panel fill, the edge ring and a deep shadow; the 372 by 209 frame with 8 px
//!   corners and a 32 high foot with the time in 14/600 at the left and the moment within reach
//!   (its marker and label) at the right. It stands 16 above the strip, centred on its position and
//!   kept inside the strip's width.
//!
//! Under either's words stands the moment's kill feed ([`super::feed`]), if it has one.
//!
//! A screen reader reads either as a tooltip: its time, and its moment after a comma.

use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::{
    Area, Color32, Context, Id, Order, Pos2, Rect, Sense, Stroke, TextureId, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole, full};
use ui_theme::theme::{self, style};

use super::feed::Feed;
use crate::markers::{self, Mark};
use crate::picture::{self, card};

/// The popup's words row: its padding above and below (`6px 4px 2px`).
const POPUP_TEXT_TOP: f32 = 6.0;
const POPUP_TEXT_BOTTOM: f32 = 2.0;
/// The card's inside, its frame's corners, the foot's inside, the gap between a moment's marker
/// and its label, and the marker's size (`.pv`, `.pv-f`, `.pv-l`).
const CARD_PAD: f32 = 6.0;
const CARD_FRAME_RADIUS: u8 = 8;
const FOOT_PAD: f32 = 6.0;
const MOMENT_GAP: f32 = 6.0;
const MOMENT_MARK: f32 = 12.0;

/// The preview popup over a strip whose top is `strip_top`, centred on `x`: `frame` (or the
/// field's ground while it loads) and below it `time` at the left and `moment` at the right.
/// Drawn on its own layer under `id`; its rect.
pub fn preview_popup(
    ctx: &Context,
    id: Id,
    (x, strip_top): (f32, f32),
    frame: Option<TextureId>,
    (time, moment, feed): (&str, &str, Feed<'_>),
) -> Rect {
    let palette = theme::palette(ctx);
    let pad = tokens::PREVIEW_PAD;
    // The words' row is one line of `line-height: normal`.
    let words = text::normal_line_height(ctx, &TypeRole::Small.font());
    let size = vec2(
        tokens::PREVIEW.x + 2.0 * pad + 2.0,
        pad + tokens::PREVIEW.y
            + POPUP_TEXT_TOP
            + words
            + POPUP_TEXT_BOTTOM
            + feed.height()
            + pad
            + 2.0,
    );
    let window = ctx.content_rect();
    let left =
        (x - size.x / 2.0).clamp(window.left(), (window.right() - size.x).max(window.left()));
    let top = (strip_top - tokens::PREVIEW_GAP - size.y).max(window.top());
    let rect = Rect::from_min_size(pos2(left, top), size);
    Area::new(id).order(Order::Tooltip).fixed_pos(rect.min).interactable(false).show(ctx, |ui| {
        read_as(ui, rect, (time, moment, feed));
        let painter = ui.painter();
        let frame_shape = egui::Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0, palette.edge))
            .corner_radius(tokens::RADIUS_MEDIUM)
            .shadow(style::popup_shadow(&palette))
            .paint(rect.shrink(1.0));
        painter.add(frame_shape);
        let picture = Rect::from_min_size(rect.min + vec2(1.0 + pad, 1.0 + pad), tokens::PREVIEW);
        painter.add(framed(picture, tokens::RADIUS_SMALL, frame, palette.field));
        let row_top = picture.bottom() + POPUP_TEXT_TOP;
        let room = tokens::PREVIEW.x - 2.0 * pad;
        let time = text::line(ui, time, TypeRole::Section.font(), palette.text_primary, room / 2.0);
        let moment =
            text::line(ui, moment, TypeRole::Small.font(), palette.text_secondary, room / 2.0);
        painter.galley(pos2(picture.left() + pad, row_top), time, palette.text_primary);
        let right = picture.right() - pad - moment.size().x;
        painter.galley(pos2(right, row_top), moment, palette.text_secondary);
        let rows = pos2(picture.left() + pad, row_top + words + POPUP_TEXT_BOTTOM);
        let rows = Rect::from_min_max(rows, pos2(picture.right() - pad, rect.bottom()));
        feed.paint(ui, rows, &palette);
    });
    rect
}

/// The full-screen preview card (module doc) over a strip in `strip`, centred on `x`: `frame` (the
/// window's ground while it loads), `time`, and the `moment` within reach with its marker. Drawn
/// on its own layer under `id`; its rect.
pub fn preview_card(
    ctx: &Context,
    id: Id,
    (x, strip): (f32, Rect),
    frame: Option<TextureId>,
    (time, moment, feed): (&str, Option<(Mark, &str)>, Feed<'_>),
) -> Rect {
    let palette = picture::PALETTE;
    let foot = full::PREVIEW_FRAME.y + full::PREVIEW_FOOT;
    let size = vec2(full::PREVIEW_CARD, 2.0 * CARD_PAD + foot + feed.height());
    let left = (x - size.x / 2.0).clamp(strip.left(), (strip.right() - size.x).max(strip.left()));
    let rect = Rect::from_min_size(pos2(left, strip.top() - full::PREVIEW_ABOVE - size.y), size);
    Area::new(id).order(Order::Tooltip).fixed_pos(rect.min).interactable(false).show(ctx, |ui| {
        read_as(ui, rect, (time, moment.map_or("", |(_, label)| label), feed));
        card::paint(ui.painter(), rect, card::POPUP);
        let picture = Rect::from_min_size(rect.min + vec2(CARD_PAD, CARD_PAD), full::PREVIEW_FRAME);
        ui.painter().add(framed(picture, CARD_FRAME_RADIUS, frame, palette.frame));
        let foot = Rect::from_min_max(
            pos2(picture.left() + FOOT_PAD, picture.bottom()),
            pos2(picture.right() - FOOT_PAD, picture.bottom() + full::PREVIEW_FOOT),
        );
        let rows = pos2(foot.right(), rect.bottom() - CARD_PAD);
        feed.paint(ui, Rect::from_min_max(foot.left_bottom(), rows), &theme::DARK);
        let middle = |height: f32| foot.center().y - height / 2.0;
        let time = text::line(
            ui,
            time,
            full::BUTTON_WORDS.font(),
            palette.text_primary,
            foot.width() / 2.0,
        );
        ui.painter().galley(pos2(foot.left(), middle(time.size().y)), time, palette.text_primary);
        let Some((marker, label)) = moment else { return };
        let room = foot.width() / 2.0 - MOMENT_MARK - MOMENT_GAP;
        let label = text::line(ui, label, TypeRole::Label.font(), palette.text_strong, room);
        let label_left = foot.right() - label.size().x;
        let mark = pos2(label_left - MOMENT_GAP - MOMENT_MARK / 2.0, foot.center().y);
        let ink = markers::color(marker, &theme::DARK);
        markers::paint(ui.painter(), mark, MOMENT_MARK, marker, ink);
        ui.painter().galley(pos2(label_left, middle(label.size().y)), label, palette.text_strong);
    });
    rect
}

/// A screen reader's words for a preview in `rect`: its time, and its moment after a comma.
fn read_as(ui: &mut egui::Ui, rect: Rect, (time, moment, feed): (&str, &str, Feed<'_>)) {
    let read = ui.allocate_rect(rect, Sense::hover());
    read.widget_info(|| {
        let mut words =
            if moment.is_empty() { time.to_owned() } else { format!("{time}, {moment}") };
        if !feed.kills.is_empty() {
            words = format!("{words}: {}", feed.said());
        }
        WidgetInfo::labeled(Role::Tooltip, true, words)
    });
}

/// A frame in `rect` with `radius` corners, or `ground` while it loads.
fn framed(rect: Rect, radius: u8, frame: Option<TextureId>, ground: Color32) -> RectShape {
    match frame {
        Some(texture) => RectShape::filled(rect, radius, Color32::WHITE)
            .with_texture(texture, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))),
        None => RectShape::filled(rect, radius, ground),
    }
}
