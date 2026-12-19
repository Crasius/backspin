//! A tile's picture and what lies on it: the clip's stored picture covering the 16:9 tile with its
//! 4 px corners, nothing else at rest. Until the sharp picture is in, the tile shows the stored
//! picture blurred (`blur(10px) brightness(.7) scale(1.15)`): its stand-in a few texels wide
//! (`crate::thumbs::stand_in`) drawn stretched, darkened and a little zoomed, which reads as the
//! same colour fields; the skeleton only while not even that is in. A clip that cannot play is
//! greyed by a translucent sheet over its picture that says why, where the file was looked for, and
//! offers Open folder.
//!
//! The overlays on a picture (a hovered tile, a hero): a bottom gradient from black at
//! [`GRADIENT_ALPHA`] to clear, the title and its words on it, and the 30 px dark plates of the
//! star and More at the top right. Everything on a picture uses the dark palette's ink because it
//! sits on the clip's own picture, not on a surface. Nothing here changes the tile's rect (UL-19):
//! the rings stand outside the picture, in the 4 px gaps between tiles.

use std::path::Path;

use egui::load::SizedTexture;
use egui::{
    Align, Color32, Id, Image, Mesh, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::feedback::skeleton::{self, Loading};

use crate::sources::Unplayable;
use crate::thumbs::Thumb;

/// The tile's corners (`border-radius: 4px`).
pub const RADIUS: u8 = tokens::RADIUS_TILE;
/// The blurred stand-in: its brightness and zoom.
const BLUR_BRIGHTNESS: f32 = 0.7;
const BLUR_SCALE: f32 = 1.15;
/// A texture narrower than a third of its tile is too small to show sharp: drawn blurred.
const SHARP_SHARE: f32 = 3.0;
/// The bottom gradient (`linear-gradient(0deg, rgba(0,0,0,.8), transparent)`).
pub const GRADIENT_ALPHA: f32 = 0.8;
/// The 30 px plates at the top right of a hovered tile, 8 in from the corner and 4 apart,
/// `rgba(0,0,0,.55)` with 8 px corners.
pub const PLATE: f32 = 30.0;
const PLATE_INSET: f32 = tokens::SPACE_S;
const PLATE_GAP: f32 = tokens::TILE_GAP;
const PLATE_ALPHA: f32 = 0.55;
/// The selection check's plate, at the top left like the plates at the right.
const CHECK_TIP_ON: &str = "Deselect (Ctrl+click, Space)";
const CHECK_TIP_OFF: &str = "Select (Ctrl+click, Space)";

const VEIL_ALPHA: f32 = 0.84;
const VEIL_PADDING: f32 = tokens::SPACE_L;
const VEIL_ICON: f32 = 18.0;
const VEIL_GAP: f32 = tokens::SPACE_S;
const VEIL_BUTTON_GAP: f32 = tokens::SPACE_XS;
/// The rows the veil's detail may wrap into before it is cut.
const VEIL_DETAIL_ROWS: usize = 3;
const OPEN_FOLDER: &str = "Open folder";

/// Paints `thumb` covering `frame` (module doc); whether it drew a picture.
pub(super) fn paint(ui: &Ui, frame: Rect, thumb: Thumb, loading: Loading) -> bool {
    if !ui.is_rect_visible(frame) {
        return false;
    }
    let palette = theme::palette(ui.ctx());
    match thumb {
        Thumb::Ready { texture, size, .. } => {
            let blurred = is_blurred(thumb, frame);
            let mut uv = cover(size, frame.size());
            let mut tint = Color32::WHITE;
            if blurred {
                uv = Rect::from_center_size(uv.center(), uv.size() / BLUR_SCALE);
                tint = Color32::from_gray(gray(BLUR_BRIGHTNESS));
            }
            Image::from_texture(SizedTexture::new(texture, size))
                .uv(uv)
                .corner_radius(RADIUS)
                .tint(tint)
                .paint_at(ui, frame);
            true
        }
        Thumb::Loading => {
            skeleton::paint(ui, frame, RADIUS.into(), loading);
            false
        }
        Thumb::Failed(_) => {
            ui.painter().rect_filled(frame, RADIUS, palette.field);
            false
        }
    }
}

/// Whether `thumb` shows as the blurred stand-in in `frame`: the tiny decode, or a picture
/// narrower than a third of the tile.
pub(super) fn is_blurred(thumb: Thumb, frame: Rect) -> bool {
    match thumb {
        Thumb::Ready { size, is_blurred, .. } => is_blurred || size.x * SHARP_SHARE < frame.width(),
        Thumb::Loading | Thumb::Failed(_) => false,
    }
}

/// The part of a `texture`-sized picture that covers a `frame`-sized slot, centred: the picture
/// fills the slot without bars and never leaves it (`object-fit: cover`).
pub(super) fn cover(texture: Vec2, frame: Vec2) -> Rect {
    let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if texture.min_elem() <= 0.0 || frame.min_elem() <= 0.0 {
        return full;
    }
    let (picture, slot) = (texture.x / texture.y, frame.x / frame.y);
    let share = if picture > slot { vec2(slot / picture, 1.0) } else { vec2(1.0, picture / slot) };
    Rect::from_center_size(pos2(0.5, 0.5), share)
}

/// A grey level of `share` of white.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share between 0 and 1 of 255"
)]
fn gray(share: f32) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The gradient over the bottom `height` of `frame`: black at `alpha` at the bottom, clear at the
/// top of the band (`linear-gradient(0deg, rgba(0,0,0,alpha), transparent)`), inside the
/// picture's rounded corners.
pub(super) fn gradient(ui: &Ui, frame: Rect, height: f32, alpha: f32) {
    let inset = f32::from(RADIUS);
    let top = frame.bottom() - height;
    let foot_top = frame.bottom() - inset;
    let at = |y: f32| Color32::from_black_alpha(gray(alpha * ((y - top) / height).clamp(0.0, 1.0)));
    let mut mesh = Mesh::default();
    mesh.colored_vertex(pos2(frame.left(), top), at(top));
    mesh.colored_vertex(pos2(frame.right(), top), at(top));
    mesh.colored_vertex(pos2(frame.left(), foot_top), at(foot_top));
    mesh.colored_vertex(pos2(frame.right(), foot_top), at(foot_top));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    ui.painter().add(mesh);
    // The last few points follow the picture's rounded corners.
    let foot = Rect::from_min_max(pos2(frame.left(), foot_top), frame.max);
    let corners = egui::CornerRadius { nw: 0, ne: 0, sw: RADIUS, se: RADIUS };
    ui.painter().rect_filled(foot, corners, at(frame.bottom() - inset / 2.0));
}

/// The ring around a tile (`box-shadow: 0 0 0 2px`): outside the picture, in the gap.
pub(super) fn ring(ui: &Ui, frame: Rect, color: Color32) {
    let stroke = Stroke::new(tokens::RING_WIDTH, color);
    ui.painter().rect_stroke(frame, RADIUS, stroke, StrokeKind::Outside);
}

/// A 30 px dark plate with `icon` at `rect` (the star and More); clicks only, no focus: the tile's
/// keys reach what it does.
pub(super) fn plate(
    ui: &Ui,
    id: Id,
    rect: Rect,
    (icon, is_on): (icons::Icon, bool),
    name: &str,
) -> Response {
    let response = ui.interact(rect, id, Sense::CLICK);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, name));
    if ui.is_rect_visible(rect) {
        let hover = ui_widgets::layout::row::hover_amount(ui, &response);
        let ground = Color32::from_black_alpha(gray(PLATE_ALPHA + 0.2 * hover));
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, ground);
        ui_widgets::glyph::paint(
            ui,
            icon.lit(is_on),
            rect.center(),
            icons::SIZE,
            theme::DARK.text_primary,
        );
    }
    response
}

/// The two plates' rects at the top right of `frame`: the star, then More.
pub(super) fn plates(frame: Rect) -> [Rect; 2] {
    let more = Rect::from_min_size(
        pos2(frame.right() - PLATE_INSET - PLATE, frame.top() + PLATE_INSET),
        Vec2::splat(PLATE),
    );
    let star = more.translate(vec2(-(PLATE + PLATE_GAP), 0.0));
    [star, more]
}

/// The selection check's rect at the top left of `frame`.
pub(super) fn check_rect(frame: Rect) -> Rect {
    Rect::from_min_size(frame.min + Vec2::splat(PLATE_INSET), Vec2::splat(PLATE))
}

/// The selection check at the top left of `frame`: an empty ring on the dark plate, the white check
/// on white while selected. It takes clicks but no focus (Space selects from the tile); a check box
/// for screen readers named after the clip.
pub(super) fn check(
    ui: &Ui,
    (owner, frame): (Id, Rect),
    (is_selected, title): (bool, &str),
) -> Response {
    let rect = check_rect(frame);
    let response = ui.interact(rect, owner.with("select check"), Sense::CLICK);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::accesskit::Role::CheckBox,
            true,
            is_selected,
            format!("Select {title}"),
        )
    });
    if ui.is_rect_visible(rect) {
        let dark = theme::DARK;
        let hover = ui_widgets::layout::row::hover_amount(ui, &response);
        let (ground, glyph, ink) = if is_selected {
            (dark.inverse, icons::CHECK, dark.frame)
        } else {
            (
                Color32::from_black_alpha(gray(PLATE_ALPHA + 0.2 * hover)),
                icons::CIRCLE,
                dark.text_primary,
            )
        };
        ui.painter().rect_filled(rect, tokens::RADIUS_CONTROL, ground);
        ui_widgets::glyph::paint(ui, glyph, rect.center(), icons::SIZE, ink);
    }
    response.on_hover_text(if is_selected { CHECK_TIP_ON } else { CHECK_TIP_OFF })
}

/// Words on a picture in the dark palette's `ink`, `font`, left-aligned at `left` with their
/// baseline box's bottom at `bottom`, cut to `width`; the galley's rect.
pub(super) fn words(
    ui: &Ui,
    (left, bottom): (f32, f32),
    line: &str,
    (font, ink): (egui::FontId, Color32),
    width: f32,
) -> Rect {
    let galley = text::line(ui, line, font, ink, width.max(0.0));
    let rect = Rect::from_min_size(pos2(left, bottom - galley.size().y), galley.size());
    ui.painter().galley(rect.min, galley, ink);
    rect
}

/// The veil of a clip that cannot play: the sheet at [`VEIL_ALPHA`] over the picture, the
/// reason beside a warning sign, under it the detail ([`Unplayable::detail`]: where the file was
/// looked for, or the decoder's own sentence, wrapped into at most [`VEIL_DETAIL_ROWS`] rows),
/// and Open folder on the frame's dark plate. The detail is also a label for screen readers and
/// tests. The button's response.
pub(super) fn veil(ui: &mut Ui, frame: Rect, reason: Unplayable, folder: &Path) -> Response {
    let palette = theme::palette(ui.ctx());
    ui.painter().rect_filled(frame, RADIUS, palette.frame.gamma_multiply(VEIL_ALPHA));
    let room = (frame.width() - 2.0 * VEIL_PADDING).max(0.0);
    let ink = palette.text_primary;
    let head_room = (room - VEIL_ICON - VEIL_GAP).max(0.0);
    let head = text::line(ui, reason.headline(), TypeRole::Label.font(), ink, head_room);
    let detail = reason.detail(folder);
    let muted = (TypeRole::Small.font(), palette.text_secondary);
    let place_galley = text::wrapped(ui, &detail, muted, (room, VEIL_DETAIL_ROWS, Align::Center));
    let button_width = buttons::width_of(ui, OPEN_FOLDER, false).min(room);
    let height = head.size().y
        + VEIL_GAP
        + place_galley.size().y
        + VEIL_GAP
        + VEIL_BUTTON_GAP
        + tokens::ROW_CONTROL;
    let centre = frame.center().x;
    let mut y = frame.center().y - height / 2.0;
    let head_left = centre - (VEIL_ICON + VEIL_GAP + head.size().x) / 2.0;
    let sign = pos2(head_left + VEIL_ICON / 2.0, y + head.size().y / 2.0);
    ui_widgets::glyph::paint(ui, icons::WARNING_CIRCLE, sign, VEIL_ICON, palette.error);
    let head_height = head.size().y;
    ui.painter().galley(pos2(head_left + VEIL_ICON + VEIL_GAP, y), head, ink);
    y += head_height + VEIL_GAP;
    let place_height = place_galley.size().y;
    let place_rect = place_galley.rect.translate(vec2(centre, y));
    ui.painter().galley(pos2(centre, y), place_galley, palette.text_secondary);
    let id = ui.scope_id().with(("veil detail", frame.min.x.to_bits(), frame.min.y.to_bits()));
    let said = ui.interact(place_rect, id, Sense::hover());
    said.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &detail));
    y += place_height + VEIL_GAP + VEIL_BUTTON_GAP;
    let slot = Rect::from_min_size(
        pos2(centre - button_width / 2.0, y),
        vec2(button_width, tokens::ROW_CONTROL),
    );
    ui.painter().rect_filled(slot, tokens::RADIUS_PILL, palette.frame);
    let tooltip = format!("Open {}", folder.display());
    ui_widgets::within(ui, slot, |ui| Button::secondary(OPEN_FOLDER).tooltip(&tooltip).show(ui))
}

#[cfg(test)]
mod tests {
    use egui::{Rect, pos2, vec2};

    use super::{cover, plates};

    #[test]
    fn the_picture_covers_its_slot_without_bars() {
        let slot = vec2(320.0, 180.0);
        assert_eq!(
            cover(vec2(640.0, 360.0), slot),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
        );
        let wide = cover(vec2(2560.0, 1080.0), slot);
        assert!(
            (wide.height() - 1.0).abs() < 1e-6 && wide.width() < 1.0,
            "ultrawide: the sides go {wide:?}"
        );
    }

    #[test]
    fn the_plates_stand_8_in_from_the_top_right_4_apart() {
        let frame = Rect::from_min_size(pos2(100.0, 50.0), vec2(230.0, 129.4));
        let [star, more] = plates(frame);
        assert_eq!(more.right_top(), pos2(322.0, 58.0));
        assert!((more.left() - star.right() - 4.0).abs() < 1e-4);
        assert_eq!(star.size(), vec2(30.0, 30.0));
    }
}
