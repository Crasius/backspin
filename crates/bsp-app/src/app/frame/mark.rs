//! The app's mark in the library's head (the replay ring): the icon alone where the wordmark stood,
//! so the head keeps its room.
//!
//! - **Not a control.** It only senses the hover, so the title bar carves no hole for it and the
//!   window drags by it as by the rest of the head's free part. Screen readers get an image named
//!   "Backspin".
//! - **Sharp at every scale.** The picture is the window icon the app already embeds (64 px,
//!   `tools/render-icon`). Scaled by the GPU from 64 px to the 28, 35 or 42 px of a 100, 125 or
//!   150 % display it would take one sample per pixel and lose the ring's edge, so it is
//!   resampled here once per display scale by area ([`resample`]) to exactly the pixels it is
//!   drawn at, and drawn on the physical pixel grid. A scale that needs more than the 64 px
//!   stretches the embedded picture.

use std::sync::OnceLock;

use egui::accesskit::Role;
use egui::{
    Color32, ColorImage, Context, Id, Rect, Response, Sense, TextureHandle, TextureOptions, Ui,
    WidgetInfo, pos2, vec2,
};

/// The mark's side in the head: a little under the head's 34 px controls, so it reads as the
/// app's sign and not as one of them (our own number).
pub const SIZE: f32 = 28.0;
/// What the mark is called.
pub const NAME: &str = "Backspin";

/// The embedded window icon: its side in pixels and its pixels, RGBA with straight alpha.
fn source() -> &'static (usize, Vec<u8>) {
    static SOURCE: OnceLock<(usize, Vec<u8>)> = OnceLock::new();
    SOURCE.get_or_init(|| {
        let icon = super::super::window_icon();
        (icon.width as usize, icon.rgba)
    })
}

/// The mark's texture and the side in pixels it was made for.
#[derive(Clone)]
struct Drawn {
    side: usize,
    texture: TextureHandle,
}

/// Draws the mark at `ui`'s cursor; its response names it for screen readers.
pub fn show(ui: &mut Ui) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(SIZE, SIZE), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, NAME));
    if ui.is_rect_visible(rect) {
        let per_point = ui.pixels_per_point();
        let side = pixels(SIZE, per_point);
        let texture = texture(ui.ctx(), side);
        // On the pixel grid, with exactly the texture's pixels.
        let corner = |at: f32| (at * per_point).round() / per_point;
        let extent = float(side) / per_point;
        let at = Rect::from_min_size(
            pos2(corner(rect.center().x - extent / 2.0), corner(rect.center().y - extent / 2.0)),
            vec2(extent, extent),
        );
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(texture.id(), at, uv, Color32::WHITE);
    }
    response
}

/// The side in pixels of `points` at `per_point` pixels per point.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a rounded side of a few dozen pixels, at least 1"
)]
fn pixels(points: f32, per_point: f32) -> usize {
    (points * per_point).round().max(1.0) as usize
}

#[expect(clippy::cast_precision_loss, reason = "a side of a few dozen pixels")]
fn float(side: usize) -> f32 {
    side as f32
}

/// The mark `side` pixels square, made once per side and kept in the context's memory.
fn texture(ctx: &Context, side: usize) -> TextureHandle {
    let id = Id::unique("bsp-app head mark");
    if let Some(drawn) = ctx.data(|data| data.get_temp::<Drawn>(id))
        && drawn.side == side
    {
        return drawn.texture;
    }
    let (from, rgba) = source();
    let image = if side < *from {
        ColorImage::from_rgba_premultiplied([side, side], &resample(rgba, *from, side))
    } else {
        ColorImage::from_rgba_unmultiplied([*from, *from], rgba)
    };
    let texture = ctx.load_texture("bsp-app head mark", image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, Drawn { side, texture: texture.clone() }));
    texture
}

/// `rgba` (`from` pixels square, straight alpha) scaled down to `to` pixels square by area: each
/// new pixel is the mean of the part of the picture it covers, weighted by how much of each old
/// pixel lies in it. The result has premultiplied alpha, as the texture wants it.
fn resample(rgba: &[u8], from: usize, to: usize) -> Vec<u8> {
    let step = float(from) / float(to);
    // The old pixels a new one covers along one axis, each with the share it covers.
    let spans = |at: usize| {
        let (start, end) = (float(at) * step, (float(at) + 1.0) * step);
        (pixels_floor(start)..from.min(pixels_ceil(end))).map(move |old| {
            let covered = end.min(float(old) + 1.0) - start.max(float(old));
            (old, covered.max(0.0))
        })
    };
    let mut out = Vec::with_capacity(to * to * 4);
    for y in 0..to {
        for x in 0..to {
            let mut sum = [0.0_f32; 4];
            let mut area = 0.0;
            for (old_y, tall) in spans(y) {
                for (old_x, wide) in spans(x) {
                    let weight = tall * wide;
                    let pixel = &rgba[(old_y * from + old_x) * 4..][..4];
                    let alpha = f32::from(pixel[3]) / 255.0;
                    for (channel, value) in sum.iter_mut().zip(pixel).take(3) {
                        *channel += f32::from(*value) * alpha * weight;
                    }
                    sum[3] += f32::from(pixel[3]) * weight;
                    area += weight;
                }
            }
            out.extend(sum.map(|channel| byte(channel / area.max(f32::EPSILON))));
        }
    }
    out
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a coordinate inside a picture of a few dozen pixels, never negative"
)]
fn pixels_floor(at: f32) -> usize {
    at.floor().max(0.0) as usize
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a coordinate inside a picture of a few dozen pixels, never negative"
)]
fn pixels_ceil(at: f32) -> usize {
    at.ceil().max(0.0) as usize
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and clamped into 0..=255 first"
)]
fn byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::{pixels, resample, source};

    /// A picture `side` square: opaque orange in its left half, clear in its right.
    fn halves(side: usize) -> Vec<u8> {
        (0..side * side)
            .flat_map(|at| if at % side < side / 2 { [249, 115, 22, 255] } else { [0, 0, 0, 0] })
            .collect()
    }

    #[test]
    fn a_smaller_picture_is_the_mean_of_what_each_pixel_covers() {
        // 4 to 2: every new pixel covers four old ones of one kind.
        assert_eq!(
            resample(&halves(4), 4, 2),
            [[249, 115, 22, 255], [0, 0, 0, 0]].concat().repeat(2)
        );
        // 4 to 1: half orange, half clear, premultiplied.
        assert_eq!(resample(&halves(4), 4, 1), [125, 58, 11, 128]);
        // 3 to 2: a new pixel covers one old pixel and half of the middle one. The first old
        // pixel of each row is white, the others are clear.
        let row: Vec<u8> = [[255, 255, 255, 255], [0, 0, 0, 0], [0, 0, 0, 0]].concat().repeat(3);
        let half = resample(&row, 3, 2);
        assert_eq!(half[..8], [170, 170, 170, 170, 0, 0, 0, 0], "two thirds of the first pixel");
    }

    #[test]
    fn the_embedded_icon_keeps_its_ring_at_the_heads_sizes() {
        let (from, rgba) = source();
        assert_eq!((*from, rgba.len()), (64, 64 * 64 * 4), "the window icon is 64 px square");
        for per_point in [1.0, 1.25, 1.5, 2.0] {
            let side = pixels(super::SIZE, per_point);
            let small = resample(rgba, *from, side);
            assert_eq!(small.len(), side * side * 4);
            let at = |x: usize, y: usize| &small[(y * side + x) * 4..][..4];
            let centre = at(side / 2, side / 2);
            assert!(centre[3] == 255 && centre[0] > 200 && centre[2] < 100, "the dot: {centre:?}");
            assert_eq!(at(0, side - 1)[3], 0, "a clear corner at {per_point}");
            let ink = small.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 0).count();
            assert!(ink * 5 > side * side, "the ring and the dot fill it at {per_point}: {ink}");
        }
    }
}
