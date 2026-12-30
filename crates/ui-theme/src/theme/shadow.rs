//! Soft shadows below small things.
//!
//! epaint draws a soft edge as a ring of triangles as wide as the blur, half of it inside the rect.
//! Below a tooltip of one line the ring takes the whole rect: its corners lie over each other then, and
//! where they do the shadow is twice as dark, a thin line on a light ground. [`Shadows`] gives such a
//! shadow less blur and rounder corners less room, before anything is painted, so it holds for the
//! shadows of egui's own frames too.

use egui::epaint::{ClippedShape, RectShape};
use egui::{Context, FullOutput, Plugin, Shape};

/// What stays inside the ring, in points.
const INSIDE: f32 = 2.0;
/// The corners a small shadow keeps before it loses blur.
const CORNER: u8 = 4;

pub(super) fn install(ctx: &Context) {
    ctx.add_plugin(Shadows);
}

struct Shadows;

impl Plugin for Shadows {
    fn debug_name(&self) -> &'static str {
        "shadows"
    }

    fn output_hook(&mut self, _: &Context, output: &mut FullOutput) {
        for ClippedShape { shape, .. } in &mut output.shapes {
            clear(shape);
        }
    }
}

fn clear(shape: &mut Shape) {
    match shape {
        Shape::Rect(rect) if rect.blur_width > 0.0 => leave_an_inside(rect),
        Shape::Vec(shapes) => shapes.iter_mut().for_each(clear),
        _ => {}
    }
}

/// Takes from the blur and the corners of `shadow` what would leave nothing between them.
fn leave_an_inside(shadow: &mut RectShape) {
    let height = shadow.rect.size().min_elem();
    let corners = &mut shadow.corner_radius;
    let largest = corners.nw.max(corners.ne).max(corners.sw).max(corners.se);
    let kept = f32::from(largest.min(CORNER));
    shadow.blur_width = shadow.blur_width.min(height - 2.0 * kept - INSIDE).max(0.0);
    let room = ((height - shadow.blur_width - INSIDE) / 2.0).max(0.0);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let most = room.min(255.0) as u8;
    for corner in [&mut corners.nw, &mut corners.ne, &mut corners.sw, &mut corners.se] {
        *corner = (*corner).min(most);
    }
}

#[cfg(test)]
mod tests {
    use egui::epaint::Mesh;
    use egui::epaint::tessellator::{TessellationOptions, Tessellator};
    use egui::{Pos2, Rect, pos2, vec2};

    use super::*;
    use crate::theme::{LIGHT, style};

    /// The shadow of a popup this high.
    fn shadow(height: f32) -> RectShape {
        let rect = Rect::from_min_size(pos2(40.0, 40.0), vec2(140.0, height));
        style::popup_shadow(&LIGHT).as_shape(rect, 10.0)
    }

    /// How much of the shadow is covered twice, in square points: triangles that are turned over.
    fn turned_over(shadow: RectShape) -> f32 {
        let options = TessellationOptions::default();
        let mut tessellator = Tessellator::new(1.0, options, [1, 1], Vec::new());
        let mut mesh = Mesh::default();
        tessellator.tessellate_rect(&shadow, &mut mesh);
        let at = |index: &u32| -> Pos2 { mesh.vertices[*index as usize].pos };
        let areas = mesh.indices.chunks_exact(3).map(|corners| {
            let [a, b, c] = [at(&corners[0]), at(&corners[1]), at(&corners[2])];
            ((b - a).x * (c - a).y - (b - a).y * (c - a).x) / 2.0
        });
        let (over, under): (Vec<f32>, Vec<f32>) = areas.partition(|area| *area > 0.0);
        over.iter().sum::<f32>().min(-under.iter().sum::<f32>())
    }

    #[test]
    fn no_part_of_a_shadow_lies_over_another() {
        // A tooltip of one line, one of two, a menu.
        for height in [22.0, 31.0, 52.0, 300.0] {
            let mut own = shadow(height);
            leave_an_inside(&mut own);
            let twice = turned_over(own);
            assert!(twice < 0.01, "{height} high: {twice} square points are covered twice");
        }
        assert!(turned_over(shadow(31.0)) > 0.01, "as epaint alone draws it");
    }

    #[test]
    fn the_shadow_of_what_is_large_stays_as_it_is() {
        let own = shadow(300.0);
        let mut cleared = own.clone();
        leave_an_inside(&mut cleared);
        assert_eq!(cleared, own);
    }
}
