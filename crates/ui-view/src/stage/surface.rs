//! A surface of an add-on's own look ([`bsp_view::Surface`]) on the screen: its triangles are those
//! of a picture without a window (`bsp_draw::mesh`), so both show the same.
//!
//! One with many points, the line of a chart, takes milliseconds to lay: its triangles are kept
//! ([`Kept`]) for as long as it is drawn in each frame as it was in the one before.

use std::sync::{Arc, Mutex, PoisonError};

use bsp_draw::mesh::{self, Pictured};
use bsp_view::{Along, Filled, Form, Pos, Rgba, Surface};
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Context, CornerRadius, Response, Stroke, StrokeKind, Ui, pos2, vec2};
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
    let light = (per_point, look::seen(hand.palette.shadow));
    let mut all = mesh::Mesh::default();
    if is_large(own) {
        ui.painter().add(Kept::laid(ui.ctx(), own, light));
        return;
    }
    mesh::surface(&mut all, own, light, &mut |before, pictured| {
        flush(ui, before, per_point);
        picture(hand, ui, &pictured, per_point);
    });
    flush(ui, &mut all, per_point);
}

/// How far a shade reaches, for what may be left out beyond the edge of the screen.
const SHADE: f32 = 48.0;

/// From so many points on the triangles of a surface are kept: two hundred lay in a tenth of the
/// time a frame has at 144 Hz.
const MANY: usize = 200;

/// Whether it is worth keeping. One with a picture is not: the picture may be on its way.
fn is_large(own: &Surface) -> bool {
    let points = |all: &[Vec<Pos>]| all.iter().map(Vec::len).sum::<usize>();
    let form = if let Form::Areas(areas) = &own.form { points(areas) } else { 0 };
    let line = if let Some(Along::Lines { lines, .. }) = &own.line { points(lines) } else { 0 };
    form + line >= MANY && !own.fills.iter().any(|own| matches!(own, Filled::Picture { .. }))
}

/// How many pixels a point has, and the colour of a shade.
type Light = (f32, Rgba);

/// The large surfaces of this frame and of the one before, so no more than what two frames show.
#[derive(Default)]
struct Kept {
    frame: u64,
    now: Vec<(Surface, Light, Arc<Mesh>)>,
    before: Vec<(Surface, Light, Arc<Mesh>)>,
}

impl Kept {
    /// The triangles of `own`: those of the last frame while nothing about it is new.
    fn laid(ctx: &Context, own: &Surface, light: Light) -> Arc<Mesh> {
        let id = egui::Id::unique("the large surfaces of views");
        let kept =
            ctx.data_mut(|data| Arc::clone(data.get_temp_mut_or_default::<Arc<Mutex<Self>>>(id)));
        let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
        let frame = ctx.cumulative_frame_nr();
        if kept.frame != frame {
            kept.frame = frame;
            kept.before = std::mem::take(&mut kept.now);
        }
        let is_same = |known: &&(Surface, Light, Arc<Mesh>)| known.1 == light && known.0 == *own;
        if let Some((.., mesh)) = kept.now.iter().find(is_same) {
            return Arc::clone(mesh);
        }
        let known = kept.before.iter().find(is_same).cloned();
        let laid = known.unwrap_or_else(|| {
            let mut all = mesh::Mesh::default();
            mesh::surface(&mut all, own, light, &mut |_, _| ());
            let mesh = drawing::mesh(&mut all, egui::Pos2::ZERO, light.0);
            (own.clone(), light, Arc::new(mesh))
        });
        let mesh = Arc::clone(&laid.2);
        kept.now.push(laid);
        mesh
    }
}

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

#[cfg(test)]
mod tests {
    use bsp_view::{Along, Form, Pos, Rect, Rgba, Surface};
    use egui::{Context, RawInput};

    use super::{Arc, Kept, Light, MANY, Mesh, is_large};

    const LIGHT: Light = (1.0, Rgba([0, 0, 0, 255]));

    /// A line through so many points, all of them this high.
    fn line(points: usize, y: f32) -> Surface {
        #[expect(clippy::cast_precision_loss, reason = "a few hundred points")]
        let lines = vec![(0..points).map(|at| Pos::new(at as f32, y)).collect()];
        Surface {
            form: Form::Open,
            around: Rect::new(Pos::new(0.0, 0.0), Pos::new(400.0, 100.0)),
            fills: Vec::new(),
            line: Some(Along::Lines { lines, width: 2.0, is_round: false, color: LIGHT.1 }),
            shade: 0.0,
        }
    }

    /// The triangles of `all` in one frame.
    fn frame(ctx: &Context, all: &[(&Surface, Light)]) -> Vec<Arc<Mesh>> {
        let mut laid = Vec::new();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            laid = all.iter().map(|(own, light)| Kept::laid(ui.ctx(), own, *light)).collect();
        });
        output.textures_delta.clear();
        laid
    }

    #[test]
    fn a_large_surface_is_laid_once_until_it_or_its_light_changes_or_it_was_away() {
        assert!(!is_large(&line(MANY - 1, 5.0)) && is_large(&line(MANY, 5.0)));
        let ctx = Context::default();
        let (low, high) = (line(MANY, 5.0), line(MANY, 50.0));
        let first = frame(&ctx, &[(&low, LIGHT), (&high, LIGHT)]);
        assert!(!first[0].is_empty() && !Arc::ptr_eq(&first[0], &first[1]));
        let again = frame(&ctx, &[(&high, LIGHT), (&low, LIGHT)]);
        assert!(Arc::ptr_eq(&again[0], &first[1]) && Arc::ptr_eq(&again[1], &first[0]));
        let sharper = frame(&ctx, &[(&low, (2.0, LIGHT.1))]);
        assert!(!Arc::ptr_eq(&sharper[0], &first[0]), "another screen has other triangles");
        assert!(!Arc::ptr_eq(&frame(&ctx, &[(&high, LIGHT)])[0], &first[1]), "kept for one frame");
    }
}
