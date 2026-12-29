//! The export's rasteriser: the triangles of a [`Mesh`] into an RGBA [`Canvas`] of a part's
//! size, which the export then blends into the frame.
//!
//! It draws the same triangles the app hands to egui, so the burned-in overlay is the one the
//! user saw in the preview: each triangle's colour is interpolated between its corners, the
//! mesh's transparent fringe is what smooths the edges, and a pixel is covered when its centre
//! lies in the triangle. An edge shared by two triangles belongs to exactly one of them (the
//! top-left rule on an edge function that is exact in both directions), so a translucent shape
//! shows no seam and no gap.
//!
//! The canvas holds premultiplied RGBA: what "over" blending onto video needs. A part is at
//! most a few hundred pixels a side and is drawn once per exported frame; nothing here runs
//! while a game is recorded.
//!
//! - [`glyph`]: the words on a drawing.

pub mod glyph;

pub use glyph::{GlyphCache, GlyphError};

use std::ops::Range;

use crate::mesh::{Mesh, Vertex};

/// An RGBA picture of one layer, premultiplied, rows from the top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/// One corner of a triangle on its way to the canvas: its place and its straight colour.
#[derive(Clone, Copy)]
struct Corner {
    pos: [f32; 2],
    colour: [f32; 4],
}

/// The edge function of the line from `a` to `b` at `p`: positive on one side, negative on the
/// other. The two points are taken in one fixed order, so the value for `b` to `a` is exactly
/// the negative.
fn edge(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    let raw =
        |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    if (a[0], a[1]) <= (b[0], b[1]) { raw(a, b) } else { -raw(b, a) }
}

/// Whether a pixel centre exactly on the edge from `a` to `b` belongs to the triangle whose
/// inside the edge function calls positive: on its top edge (level, the inside below it) and
/// on a left edge (running up, the inside right of it) it does.
fn owns(a: [f32; 2], b: [f32; 2]) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dy == 0.0 && dx > 0.0) || dy < 0.0
}

/// The pixels of row `y` a triangle can have among `columns`: a little more than it has, for whether
/// one is in it the edge functions say. A long thin one has few in its box.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "pixel coordinates of a canvas"
)]
fn within(corners: [[f32; 2]; 3], y: u32, columns: Range<u32>) -> Range<u32> {
    let (y, [a, b, c]) = (y as f32 + 0.5, corners);
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for (from, to) in [(a, b), (b, c), (c, a)] {
        let (from, to) = if from[1] <= to[1] { (from, to) } else { (to, from) };
        if y < from[1] - 0.01 || y > to[1] + 0.01 {
            continue;
        }
        let (across, down) = (to[0] - from[0], to[1] - from[1]);
        if down < 0.01 {
            (low, high) = (low.min(from[0]).min(to[0]), high.max(from[0]).max(to[0]));
            continue;
        }
        let at = from[0] + across * ((y - from[1]) / down).clamp(0.0, 1.0);
        // The flatter an edge the further beside it rounding finds a pixel.
        let off = (across / down).abs() * 1e-3;
        (low, high) = (low.min(at - off), high.max(at + off));
    }
    if low > high {
        return 0..0;
    }
    let start = ((low - 1.0).max(0.0) as u32).max(columns.start);
    start..((high + 2.0).max(0.0) as u32).min(columns.end).max(start)
}

impl Canvas {
    /// A clear canvas of `width` by `height` pixels.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, pixels: vec![0; width as usize * height as usize * 4] }
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Makes it `width` by `height` clear pixels.
    pub fn restart(&mut self, width: u32, height: u32) {
        (self.width, self.height) = (width, height);
        self.pixels.clear();
        self.pixels.resize(width as usize * height as usize * 4, 0);
    }

    /// Lays `over`, premultiplied RGBA of this one's size, over what is there.
    pub(crate) fn lay(&mut self, over: &[u8]) {
        let pixels = self.pixels.as_chunks_mut::<4>().0.iter_mut();
        for (under, over) in pixels.zip(over.as_chunks::<4>().0) {
            let left = 255 - u32::from(over[3]);
            for (under, over) in under.iter_mut().zip(over) {
                let kept = (u32::from(*under) * left + 127) / 255;
                *under = over.saturating_add(u8::try_from(kept).unwrap_or(u8::MAX));
            }
        }
    }

    /// The pixels as premultiplied RGBA, four bytes each, rows from the top.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Makes every pixel clear again.
    pub fn clear(&mut self) {
        self.pixels.fill(0);
    }

    /// The pixel at `x`, `y` as premultiplied RGBA; clear outside the canvas.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let inside = x < self.width && y < self.height;
        let bytes = self.pixels.get(at..at + 4).filter(|_| inside);
        bytes.and_then(|bytes| <[u8; 4]>::try_from(bytes).ok()).unwrap_or([0; 4])
    }

    /// Blends a straight colour over the pixel at `x`, `y`.
    fn blend(&mut self, x: u32, y: u32, colour: [f32; 4]) {
        let alpha = (colour[3] / 255.0).clamp(0.0, 1.0);
        if alpha <= 0.0 || x >= self.width || y >= self.height {
            return;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let Some(pixel) = self.pixels.get_mut(at..at + 4) else { return };
        let over = [colour[0] * alpha, colour[1] * alpha, colour[2] * alpha, colour[3]];
        for (under, over) in pixel.iter_mut().zip(over) {
            let blended = over + f32::from(*under) * (1.0 - alpha);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=255 before the cast"
            )]
            let byte = blended.round().clamp(0.0, 255.0) as u8;
            *under = byte;
        }
    }

    pub(crate) fn into_pixels(self) -> Vec<u8> {
        self.pixels
    }

    /// Draws `mesh` with its origin at `offset` pixels from the canvas's top left corner.
    pub fn draw(&mut self, mesh: &Mesh, offset: [f32; 2]) {
        self.draw_part(mesh, 0..mesh.indices.len(), offset);
    }

    /// Draws the triangles of `mesh` whose indices lie in `part`.
    pub(crate) fn draw_part(&mut self, mesh: &Mesh, part: Range<usize>, offset: [f32; 2]) {
        let corner = |index: &u32| {
            let Vertex { pos, colour } = *mesh.vertices.get(*index as usize)?;
            Some(Corner {
                pos: [pos[0] + offset[0], pos[1] + offset[1]],
                colour: colour.map(f32::from),
            })
        };
        for triangle in mesh.indices.get(part).unwrap_or(&[]).as_chunks::<3>().0 {
            let mut corners = triangle.iter().filter_map(corner);
            if let (Some(a), Some(b), Some(c)) = (corners.next(), corners.next(), corners.next()) {
                self.triangle(a, b, c);
            }
        }
    }

    fn triangle(&mut self, a: Corner, mut b: Corner, mut c: Corner) {
        let mut area = edge(a.pos, b.pos, c.pos);
        if area < 0.0 {
            (b, c) = (c, b);
            area = -area;
        }
        if area <= 0.0 || !area.is_finite() {
            return;
        }
        let bound = |axis: usize, limit: u32| {
            let values = [a.pos[axis], b.pos[axis], c.pos[axis]];
            let low = values.iter().copied().fold(f32::INFINITY, f32::min).floor().max(0.0);
            let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max).ceil();
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "clamped to the canvas, which is at most u32 wide"
            )]
            let range = (low as u32).min(limit)..(high.clamp(0.0, limit as f32) as u32).min(limit);
            range
        };
        let (columns, rows) = (bound(0, self.width), bound(1, self.height));
        let sides = [(b, c), (c, a), (a, b)];
        for y in rows {
            for x in within([a.pos, b.pos, c.pos], y, columns.clone()) {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "pixel coordinates of a small canvas"
                )]
                let centre = [x as f32 + 0.5, y as f32 + 0.5];
                let weights = sides.map(|(from, to)| {
                    let weight = edge(from.pos, to.pos, centre);
                    (weight > 0.0 || (weight == 0.0 && owns(from.pos, to.pos))).then_some(weight)
                });
                let [Some(wa), Some(wb), Some(wc)] = weights else { continue };
                let colour = std::array::from_fn(|channel| {
                    (a.colour[channel] * wa + b.colour[channel] * wb + c.colour[channel] * wc)
                        / area
                });
                self.blend(x, y, colour);
            }
        }
    }
}

#[cfg(test)]
mod tests;
