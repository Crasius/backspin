//! The neutral sample scene behind the parts on the overlay page for all games: a sky and ground
//! gradient, a horizon of hills, a few blocks of buildings, a crosshair and HUD blocks at the
//! places games put them, drawn with painter shapes in the picture's own colours (the player's dark
//! ground in both palettes). Never a real game's image: a game's page shows the still of its newest
//! clip instead.
//!
//! The shapes are stated on a 1920 by 1080 picture and scaled to the rect they are drawn in, so
//! the scene zooms with the canvas. They are built only when that rect changes ([`Scene`]).

use std::sync::Arc;

use egui::epaint::{Vertex, WHITE_UV};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, vec2};

/// The picture size the shapes are stated for.
const SIZE: (f32, f32) = (1920.0, 1080.0);

const fn rgb(red: u8, green: u8, blue: u8) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

/// The scene as drawn for one rect.
#[derive(Default)]
pub struct Scene {
    rect: Option<Rect>,
    shapes: Vec<Shape>,
}

impl Scene {
    /// Paints the scene into `rect` with `painter`, built again only for a new rect.
    pub fn paint(&mut self, painter: &Painter, rect: Rect) {
        if self.rect != Some(rect) {
            self.rect = Some(rect);
            self.shapes = build(rect);
        }
        painter.extend(self.shapes.iter().cloned());
    }
}

/// The point `(x, y)` of the 1920 by 1080 scene in `rect`.
fn at(rect: Rect, (x, y): (f32, f32)) -> Pos2 {
    rect.min + vec2(x / SIZE.0 * rect.width(), y / SIZE.1 * rect.height())
}

/// A vertical gradient over the band `top..bottom` of the scene, through `stops` (share, colour).
fn gradient(rect: Rect, (top, bottom): (f32, f32), stops: &[(f32, Color32)]) -> Shape {
    let mut mesh = Mesh::default();
    for (index, (share, colour)) in stops.iter().enumerate() {
        let y = top + (bottom - top) * share;
        for x in [0.0, SIZE.0] {
            mesh.vertices.push(Vertex { pos: at(rect, (x, y)), uv: WHITE_UV, color: *colour });
        }
        if index > 0 {
            let base = u32::try_from(index * 2).unwrap_or(0);
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base + 1, base);
        }
    }
    Shape::mesh(Arc::new(mesh))
}

/// A convex polygon of scene points.
fn polygon(rect: Rect, points: &[(f32, f32)], fill: Color32) -> Shape {
    let points = points.iter().map(|point| at(rect, *point)).collect();
    Shape::convex_polygon(points, fill, Stroke::NONE)
}

/// The hills along the horizon: the band under the line through `ridge` down to `foot`.
fn ridge(rect: Rect, ridge: &[(f32, f32)], foot: f32, fill: Color32) -> Shape {
    let mut mesh = Mesh::default();
    for (index, (x, y)) in ridge.iter().enumerate() {
        mesh.colored_vertex(at(rect, (*x, *y)), fill);
        mesh.colored_vertex(at(rect, (*x, foot)), fill);
        if index > 0 {
            let base = u32::try_from(index * 2).unwrap_or(0);
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base + 1, base);
        }
    }
    Shape::mesh(Arc::new(mesh))
}

/// A rounded block of the HUD.
fn block(rect: Rect, (x, y, w, h): (f32, f32, f32, f32), alpha: f32) -> Shape {
    let scale = rect.height() / SIZE.1;
    let corner = (h / 2.0).min(6.0) * scale;
    let shape = Rect::from_min_max(at(rect, (x, y)), at(rect, (x + w, y + h)));
    Shape::rect_filled(shape, corner, Color32::WHITE.gamma_multiply(alpha))
}

/// The scene's shapes in `rect` (module doc).
fn build(rect: Rect) -> Vec<Shape> {
    let mut shapes = backdrop(rect);
    marks(rect, &mut shapes);
    shapes
}

/// The sky, the hills and the buildings.
fn backdrop(rect: Rect) -> Vec<Shape> {
    let scale = rect.height() / SIZE.1;
    vec![
        gradient(
            rect,
            (0.0, 580.0),
            &[
                (0.0, rgb(0x1d, 0x2a, 0x44)),
                (0.6, rgb(0x5d, 0x5f, 0x7c)),
                (1.0, rgb(0xc2, 0x94, 0x6e)),
            ],
        ),
        gradient(
            rect,
            (560.0, 1080.0),
            &[(0.0, rgb(0x4a, 0x44, 0x3f)), (1.0, rgb(0x19, 0x18, 0x17))],
        ),
        Shape::circle_filled(
            at(rect, (1330.0, 470.0)),
            70.0 * scale,
            rgb(0xf0, 0xc8, 0x96).gamma_multiply(0.55),
        ),
        ridge(
            rect,
            &[
                (0.0, 560.0),
                (220.0, 430.0),
                (420.0, 520.0),
                (640.0, 400.0),
                (900.0, 540.0),
                (1180.0, 450.0),
                (1460.0, 530.0),
                (1700.0, 420.0),
                (1920.0, 520.0),
            ],
            580.0,
            rgb(0x2c, 0x33, 0x47),
        ),
        polygon(
            rect,
            &[(0.0, 250.0), (430.0, 400.0), (430.0, 760.0), (0.0, 980.0)],
            rgb(0x23, 0x26, 0x2f),
        ),
        polygon(
            rect,
            &[(430.0, 400.0), (560.0, 440.0), (560.0, 700.0), (430.0, 760.0)],
            rgb(0x30, 0x34, 0x3f),
        ),
        polygon(
            rect,
            &[(1210.0, 380.0), (1460.0, 380.0), (1460.0, 630.0), (1210.0, 630.0)],
            rgb(0x2a, 0x2d, 0x36),
        ),
        polygon(
            rect,
            &[(1460.0, 380.0), (1560.0, 420.0), (1560.0, 610.0), (1460.0, 630.0)],
            rgb(0x38, 0x3c, 0x48),
        ),
        polygon(
            rect,
            &[(820.0, 500.0), (970.0, 500.0), (970.0, 610.0), (820.0, 610.0)],
            rgb(0x3a, 0x3d, 0x47),
        ),
    ]
}

/// The ground's lines, the crosshair and the HUD over the backdrop.
fn marks(rect: Rect, shapes: &mut Vec<Shape>) {
    let scale = rect.height() / SIZE.1;
    // The ground's lines toward the vanishing point.
    let line = Stroke::new(2.0 * scale, Color32::from_black_alpha(56));
    for x in [0.0, 480.0, 960.0, 1440.0, 1920.0] {
        shapes.push(Shape::line_segment([at(rect, (960.0, 580.0)), at(rect, (x, 1080.0))], line));
    }
    for y in [700.0, 860.0] {
        shapes.push(Shape::line_segment([at(rect, (0.0, y)), at(rect, (1920.0, y))], line));
    }
    // The crosshair.
    let cross = Stroke::new(2.5 * scale, Color32::WHITE.gamma_multiply(0.85));
    for (from, to) in [
        ((960.0, 524.0), (960.0, 510.0)),
        ((960.0, 556.0), (960.0, 570.0)),
        ((944.0, 540.0), (930.0, 540.0)),
        ((976.0, 540.0), (990.0, 540.0)),
    ] {
        shapes.push(Shape::line_segment([at(rect, from), at(rect, to)], cross));
    }
    // The HUD: a map top right, a name and its line top left, health at the foot, the weapon
    // bottom right.
    let map = at(rect, (1760.0, 160.0));
    shapes.push(Shape::circle_filled(map, 104.0 * scale, Color32::WHITE.gamma_multiply(0.1)));
    let rim = Stroke::new(2.0 * scale, Color32::WHITE.gamma_multiply(0.3));
    shapes.push(Shape::circle_stroke(map, 104.0 * scale, rim));
    for (part, alpha) in [
        ((96.0, 60.0, 250.0, 20.0), 0.2),
        ((96.0, 92.0, 190.0, 20.0), 0.14),
        ((800.0, 990.0, 320.0, 16.0), 0.16),
        ((800.0, 990.0, 210.0, 16.0), 0.5),
        ((1640.0, 950.0, 92.0, 56.0), 0.34),
        ((1744.0, 972.0, 80.0, 34.0), 0.16),
    ] {
        shapes.push(block(rect, part, alpha));
    }
    shapes.push(polygon(
        rect,
        &[(1250.0, 1080.0), (1400.0, 800.0), (1480.0, 770.0), (1560.0, 1080.0)],
        rgb(0x10, 0x11, 0x14),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    /// The scene fills its rect and is built once per rect.
    #[test]
    fn the_scene_is_built_once_per_rect_and_stays_in_it() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(960.0, 540.0));
        let shapes = build(rect);
        assert!(shapes.len() > 20);
        let bounds =
            shapes.iter().map(Shape::visual_bounding_rect).fold(Rect::NOTHING, Rect::union);
        assert!(rect.expand(2.0).contains_rect(bounds), "{bounds:?}");
        assert!(bounds.width() >= rect.width() - 0.5 && bounds.height() >= rect.height() - 0.5);
    }
}
