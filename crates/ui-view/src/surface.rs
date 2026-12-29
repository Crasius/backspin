//! A surface of an add-on's own look ([`bsp_view::Surface`]) on the screen: its triangles are those
//! of a picture without a window (`bsp_draw::mesh`), so both show the same.

use std::sync::Arc;

use bsp_draw::mesh::{self, Pictured};
use bsp_view::{Rgba, Surface};
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, CornerRadius, Response, Stroke, StrokeKind, Ui, pos2, vec2};
use ui_theme::theme::{Palette, tokens};
use ui_widgets::focus;
use ui_widgets::layout::row;

use crate::drawing;
use crate::look;
use crate::painter::Hand;
use crate::parts::Shown;
use crate::stage::rect;

/// Paints `own`, with the pictures of the view's add-on.
pub(crate) fn paint(hand: &mut Hand<'_, '_>, ui: &Ui, own: &Surface) {
    // A shade reaches out of its form.
    let around = rect(own.around).expand(if own.shade > 0.0 { SHADE } else { 0.0 });
    if !ui.is_rect_visible(around) {
        return;
    }
    let per_point = ui.ctx().pixels_per_point().max(f32::EPSILON);
    let mut all = mesh::Mesh::default();
    let light = (per_point, look::seen(hand.palette.shadow));
    mesh::surface(&mut all, own, light, &mut |before, pictured| {
        flush(ui, before, per_point);
        picture(hand, ui, &pictured, per_point);
    });
    flush(ui, &mut all, per_point);
}

/// How far a shade reaches, for what may be left out beyond the edge of the screen.
const SHADE: f32 = 48.0;

fn flush(ui: &Ui, mesh: &mut mesh::Mesh, per_point: f32) {
    if !mesh.indices.is_empty() {
        ui.painter().add(drawing::mesh(mesh, egui::Pos2::ZERO, per_point));
    }
}

/// A ground that is a picture. While it is on its way its place is a quiet surface.
fn picture(hand: &mut Hand<'_, '_>, ui: &Ui, own: &Pictured<'_>, per_point: f32) {
    let place = rect(own.around);
    let room = egui::Rect::from_min_max(
        (place.min.to_vec2() / per_point).to_pos2(),
        (place.max.to_vec2() / per_point).to_pos2(),
    );
    let addon = &hand.added.addon;
    let shown = hand.painter.pictures.picture(ui.ctx(), addon, own.picture, room.size());
    let mut mesh = match shown {
        Shown::Ready(texture, size) => {
            let [from, to] = own.shares([size.x, size.y]);
            let part = |at: [f32; 2]| {
                let across = (at[0] - place.min.x) / place.width().max(f32::EPSILON);
                let down = (at[1] - place.min.y) / place.height().max(f32::EPSILON);
                pos2(from[0] + (to[0] - from[0]) * across, from[1] + (to[1] - from[1]) * down)
            };
            let mut mesh = Mesh::with_texture(texture);
            mesh.vertices.extend(own.mesh.vertices.iter().map(|own| Vertex {
                pos: (vec2(own.pos[0], own.pos[1]) / per_point).to_pos2(),
                uv: part(own.pos),
                color: Color32::from_white_alpha(own.colour[3]),
            }));
            mesh
        }
        Shown::Loading | Shown::Missing => {
            let Rgba([red, green, blue, _]) = look::seen(hand.palette.raise);
            let mut mesh = Mesh::default();
            mesh.vertices.extend(own.mesh.vertices.iter().map(|own| Vertex {
                pos: (vec2(own.pos[0], own.pos[1]) / per_point).to_pos2(),
                uv: egui::epaint::WHITE_UV,
                color: Color32::from_rgba_unmultiplied(red, green, blue, own.colour[3]),
            }));
            mesh
        }
    };
    mesh.indices.extend_from_slice(&own.mesh.indices);
    ui.painter().add(Arc::new(mesh));
}

/// What the app shows by itself on the surface of the widget `own`: its ring for the keyboard, and
/// where `is_felt` the hand over it and on it.
pub(crate) fn felt(
    ui: &Ui,
    palette: &Palette,
    own: &Response,
    (place, corners, is_felt): (egui::Rect, [f32; 4], bool),
) {
    let radius = round(corners);
    if is_felt {
        let fill = row::state_fill(ui, own, Color32::TRANSPARENT);
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(place, radius, fill);
        }
    }
    if own.has_focus() && focus::is_visible(ui.ctx()) {
        let ring = place.expand(tokens::FOCUS_GAP);
        let stroke = Stroke::new(tokens::FOCUS_WIDTH, palette.accent);
        ui.painter().rect_stroke(ring, radius + 2, stroke, StrokeKind::Outside);
        focus::drew_own_ring(ui.ctx(), own.id);
    }
}

/// Corners in points as egui has them: top left, top right, bottom right, bottom left.
pub(crate) fn round(corners: [f32; 4]) -> CornerRadius {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte's range")]
    let [nw, ne, se, sw] = corners.map(|own| own.clamp(0.0, 255.0).round() as u8);
    CornerRadius { nw, ne, sw, se }
}
