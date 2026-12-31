//! Icons as textures (the parent module's Rendering): resvg rasterises an icon's SVG at the exact
//! pixel size it is drawn at, once per size and display scale, into a coverage texture the
//! caller's colour tints; the textures live in the context's memory for the session.
//!
//! Why resvg: the drawings use what makes the style (round caps and joins, arcs, masks for the
//! cut-outs), and a filled, anti-aliased rasteriser for those is far more than a few lines of
//! our own; egui's own tessellator fills only convex paths. resvg (MIT or Apache-2.0) is pure
//! Rust, and without its default features it reads no fonts, decodes no raster images and pulls
//! in only its SVG tree and tiny-skia. Only the UI process links it: the recorder has no UI crate.

use std::collections::HashMap;
use std::sync::Arc;

use egui::epaint::{Brush, RectShape};
use egui::{Color32, ColorImage, Context, Id, Painter, Pos2, Rect, TextureHandle, pos2, vec2};
use resvg::{tiny_skia, usvg};

use super::Icon;

/// The grid every drawing is made on.
const GRID: f32 = 24.0;
/// The largest side an icon is rasterised at, in pixels (our own cap; the largest icon the app
/// draws is 26 points, at most 104 pixels at 400 % scale).
const LARGEST: f32 = 256.0;

/// Paints `icon` `size` points square, centred on `center` and tinted `color`. The square sits on
/// the physical pixel grid and the texture has exactly its pixels, so the icon is as sharp as the
/// display allows.
pub fn paint(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let ctx = painter.ctx();
    let per_point = ctx.pixels_per_point();
    let pixels = (size * per_point).round().clamp(1.0, LARGEST);
    let corner = |at: f32| ((at * per_point) - pixels / 2.0).round() / per_point;
    let extent = pixels / per_point;
    let min = pos2(corner(center.x), corner(center.y));
    let rect = Rect::from_min_size(min, vec2(extent, extent));
    if !painter.clip_rect().intersects(rect) {
        return;
    }
    let mut shape = RectShape::filled(rect, 0, color);
    shape.brush = Some(brush(ctx, icon, whole_pixels(pixels)));
    painter.add(shape);
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole number clamped to 1..=LARGEST"
)]
fn whole_pixels(pixels: f32) -> u16 {
    pixels as u16
}

/// One rasterised icon: its texture, kept alive, and the brush that paints it.
#[derive(Clone)]
struct Drawn {
    _texture: TextureHandle,
    brush: Arc<Brush>,
}

/// Every icon rasterised this session, by icon and pixel size.
#[derive(Clone, Default)]
struct Cache(HashMap<(Icon, u16), Drawn>);

fn cache_id() -> Id {
    Id::unique("ui_theme::theme::icons::raster")
}

/// The brush of `icon` at `pixels`: from the cache, or rasterised and cached on first use.
fn brush(ctx: &Context, icon: Icon, pixels: u16) -> Arc<Brush> {
    let key = (icon, pixels);
    let cached = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(cache_id())
            .0
            .get(&key)
            .map(|drawn| Arc::clone(&drawn.brush))
    });
    if let Some(brush) = cached {
        return brush;
    }
    let image = rasterize(icon, pixels);
    let name = format!("icon {} {pixels} px", icon.name());
    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let brush = Arc::new(Brush { fill_texture_id: texture.id(), uv });
    let drawn = Drawn { _texture: texture, brush: Arc::clone(&brush) };
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Cache>(cache_id()).0.insert(key, drawn));
    brush
}

/// Lets every rasterised icon go; each is made again when it is drawn next.
pub fn forget(ctx: &Context) {
    ctx.data_mut(|data| data.remove_temp::<Cache>(cache_id()));
}

/// `icon` rasterised `pixels` square: white, its coverage in the alpha.
fn rasterize(icon: Icon, pixels: u16) -> ColorImage {
    let side = usize::from(pixels);
    let pixmap = render(icon, u32::from(pixels), 0.0, f32::from(pixels));
    ColorImage::from_rgba_premultiplied([side, side], pixmap.data())
}

/// `icon` drawn `size` pixels square at `offset` from the top left of a `canvas` pixels square.
fn render(icon: Icon, canvas: u32, offset: f32, size: f32) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_data(icon.svg(), &usvg::Options::default())
        .expect("an embedded icon is valid SVG (the drawing tests parse every one)");
    let mut pixmap = tiny_skia::Pixmap::new(canvas, canvas).expect("a canvas of at least 1 pixel");
    let scale = size / GRID;
    let transform = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, offset, offset);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
}

#[cfg(test)]
pub(super) mod tests {
    use egui::{Color32, Context, RawInput, pos2};

    use super::{Cache, Icon, cache_id, paint, render};

    /// The size every icon must read at.
    const SMALLEST: u16 = 16;
    /// Room around the box in the test canvas, where nothing may be drawn.
    const MARGIN: u16 = 4;

    /// `icon` at 16 px covers a real part of its box and draws nothing outside it.
    pub(in crate::theme::icons) fn assert_drawn(icon: Icon) {
        let canvas = SMALLEST + 2 * MARGIN;
        let pixmap = render(icon, u32::from(canvas), f32::from(MARGIN), f32::from(SMALLEST));
        let (mut inside, mut outside) = (0_u32, 0_u32);
        for (index, pixel) in pixmap.pixels().iter().enumerate() {
            let alpha = u32::from(pixel.alpha());
            let (x, y) = (index % usize::from(canvas), index / usize::from(canvas));
            let box_range = usize::from(MARGIN)..usize::from(MARGIN + SMALLEST);
            if box_range.contains(&x) && box_range.contains(&y) {
                inside += alpha;
            } else {
                outside += alpha;
            }
        }
        let area = u32::from(SMALLEST) * u32::from(SMALLEST) * 255;
        let coverage = f64::from(inside) / f64::from(area);
        assert!(coverage > 0.08, "{}: only {coverage:.3} of its box is drawn", icon.name());
        assert!(coverage < 0.8, "{}: {coverage:.3} of its box is a blob", icon.name());
        assert_eq!(outside, 0, "{}: drawn outside its 24 by 24 box", icon.name());
    }

    /// The second frame paints from the cache: one texture per icon and pixel size, whatever
    /// the colour, and one more for another size.
    #[test]
    fn each_size_is_rasterised_once() {
        let ctx = Context::default();
        let frame = |size: f32| {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                for color in [Color32::WHITE, Color32::RED] {
                    paint(ui.painter(), super::super::GEAR, pos2(20.0, 20.0), size, color);
                    paint(ui.painter(), super::super::GEAR, pos2(40.5, 20.3), size, color);
                }
            });
            output.textures_delta.clear();
        };
        let cached =
            || ctx.data_mut(|data| data.get_temp_mut_or_default::<Cache>(cache_id()).0.len());
        frame(16.0);
        frame(16.0);
        assert_eq!(cached(), 1, "one texture for both places and both colours");
        frame(18.0);
        assert_eq!(cached(), 2, "another size, another texture");
    }
}
