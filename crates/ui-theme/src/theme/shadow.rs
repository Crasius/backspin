//! Soft shadows below small things.
//!
//! epaint draws a soft edge as a ring of triangles as wide as the blur, half of it inside the rect.
//! Below a tooltip of one line the ring takes the whole rect: its corners lie over each other then, and
//! where they do the shadow is twice as dark, a thin line on a light ground. [`Shadows`] makes the
//! half inside of such a ring narrower, before anything is painted, so it holds for the shadows of
//! egui's own frames too. What is seen of the shadow, the half outside, stays as it was.

use egui::epaint::{ClippedShape, RectShape};
use egui::{Context, FullOutput, Plugin, Shape};

/// What stays inside the ring, in points. With two of them epaint's rounding to pixels makes some
/// rings close all the same.
const INSIDE: f32 = 3.0;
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

/// Makes the inner half of the ring of `shadow` narrower where nothing would be left between its
/// corners.
fn leave_an_inside(shadow: &mut RectShape) {
    let smallest = shadow.rect.size().min_elem();
    let corners = &mut shadow.corner_radius;
    let largest = corners.nw.max(corners.ne).max(corners.sw).max(corners.se);
    // As epaint limits it.
    let outside = shadow.blur_width.min(smallest) / 2.0;
    let most = (smallest - INSIDE) / 2.0;
    let inside = outside.min(most - f32::from(largest.min(CORNER))).max(0.0);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let room = (most - inside).clamp(0.0, 255.0) as u8;
    for corner in [&mut corners.nw, &mut corners.ne, &mut corners.sw, &mut corners.se] {
        *corner = (*corner).min(room);
    }
    if inside < outside {
        // The ring reaches as far out as before, and is half as dark as the shadow at the rect.
        shadow.rect = shadow.rect.expand((outside - inside) / 2.0);
        shadow.blur_width = outside + inside;
        shadow.fill = shadow.fill.gamma_multiply((outside + inside) / (2.0 * outside));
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
    fn turned_over(shadow: &RectShape, pixels_per_point: f32) -> f32 {
        let options = TessellationOptions::default();
        let mut tessellator = Tessellator::new(pixels_per_point, options, [1, 1], Vec::new());
        let mut mesh = Mesh::default();
        tessellator.tessellate_rect(shadow, &mut mesh);
        let at = |index: u32| -> Pos2 { mesh.vertices[index as usize].pos };
        let areas = mesh.indices.as_chunks::<3>().0.iter().map(|corners| {
            let [a, b, c] = corners.map(at);
            ((b - a).x * (c - a).y - (b - a).y * (c - a).x) / 2.0
        });
        let (over, under): (Vec<f32>, Vec<f32>) = areas.partition(|area| *area > 0.0);
        over.iter().sum::<f32>().min(-under.iter().sum::<f32>())
    }

    #[test]
    fn no_part_of_a_shadow_lies_over_another() {
        // From the handle of the rail over a tooltip to a menu, on every usual screen.
        for (height, pixels_per_point) in (20..=130_u8)
            .flat_map(|half| [1.0, 1.25, 1.5, 2.0].map(|own| (f32::from(half) / 2.0, own)))
        {
            let mut own = shadow(height);
            leave_an_inside(&mut own);
            let twice = turned_over(&own, pixels_per_point);
            assert!(twice < 0.01, "{height} high, {pixels_per_point}: {twice} square points twice");
        }
        assert!(turned_over(&shadow(31.0), 1.0) > 0.01, "as epaint alone draws it");
    }

    #[test]
    fn a_small_shadow_is_seen_as_far_and_as_dark_as_epaint_has_it() {
        for height in [12.0, 31.0] {
            let own = shadow(height);
            let mut cleared = own.clone();
            leave_an_inside(&mut cleared);
            // epaint has no blur wider than the thing.
            let outside = own.blur_width.min(height) / 2.0;
            let reach = cleared.rect.expand(cleared.blur_width / 2.0);
            assert!(reach.expand(0.01).contains_rect(own.rect.expand(outside)), "{height} high");
            assert!(own.rect.expand(outside + 0.01).contains_rect(reach), "{height} high");
            let at_the_rect = f32::from(cleared.fill.a()) * outside / cleared.blur_width;
            let before = f32::from(own.fill.a()) / 2.0;
            assert!((at_the_rect - before).abs() < 1.0, "{height} high: {at_the_rect} {before}");
        }
    }

    #[test]
    fn the_shadow_of_what_is_large_stays_as_it_is() {
        let own = shadow(300.0);
        let mut cleared = own.clone();
        leave_an_inside(&mut cleared);
        assert_eq!(cleared, own);
    }
}
