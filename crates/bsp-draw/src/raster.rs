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
//! A large triangle of one colour, a plate's, is filled row by row in whole numbers. The result is
//! the same: what a pixel takes is a whole number of 255ths, so it never lies on a half, and the
//! way over fractions misses it by far less than its distance from the next half
//! ([`FLAT_AREA`]).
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

/// Twice the area in pixels from which a triangle of one colour is filled in whole numbers. The
/// weights of a smaller one add up to its area less exactly, and its colour then comes out a
/// little beside its own.
const FLAT_AREA: f32 = 128.0;

/// The edge function of the line from one point to another: positive on one side of it, negative on
/// the other. The two points are taken in one fixed order, so the value of the line back is
/// exactly the negative.
#[derive(Clone, Copy)]
struct Edge {
    at: [f32; 2],
    across: f32,
    down: f32,
    /// -1 where the points were turned.
    sign: f32,
    /// Whether a pixel centre exactly on the line belongs to the triangle whose inside the function
    /// calls positive: on its top edge (level, the inside below it) and on a left edge (running
    /// up, the inside right of it) it does.
    owns: bool,
}

impl Edge {
    fn new(from: [f32; 2], to: [f32; 2]) -> Self {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let owns = (dy == 0.0 && dx > 0.0) || dy < 0.0;
        let is_turned = (from[0], from[1]) > (to[0], to[1]);
        let (at, end, sign) = if is_turned { (to, from, -1.0) } else { (from, to, 1.0) };
        Self { at, across: end[0] - at[0], down: end[1] - at[1], sign, owns }
    }

    /// Its part that is the same for a whole row of pixels.
    fn row(&self, y: f32) -> f32 {
        self.across * (y - self.at[1])
    }

    fn value(&self, row: f32, x: f32) -> f32 {
        (row - self.down * (x - self.at[0])) * self.sign
    }

    fn has(&self, value: f32) -> bool {
        value > 0.0 || (value == 0.0 && self.owns)
    }
}

/// So few columns are looked at one by one: asking which of them a triangle can have costs more.
const FEW_COLUMNS: usize = 4;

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

    /// The pixels of row `y` in `columns`, which lie on the canvas.
    fn row(&mut self, y: u32, columns: Range<u32>) -> &mut [[u8; 4]] {
        let start = y as usize * self.width as usize;
        let row = start + columns.start as usize..start + columns.end as usize;
        self.pixels.as_chunks_mut::<4>().0.get_mut(row).unwrap_or_default()
    }

    /// Blends a straight colour over the pixel at `x`, `y`; nothing outside the canvas.
    fn blend(&mut self, x: u32, y: u32, colour: [f32; 4]) {
        if x < self.width
            && let Some(pixel) = self.row(y, x..x + 1).first_mut()
        {
            blend(pixel, colour);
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
        let colour = |index: &u32| mesh.vertices.get(*index as usize).map(|own| own.colour);
        for triangle in mesh.indices.get(part).unwrap_or(&[]).as_chunks::<3>().0 {
            let mut corners = triangle.iter().filter_map(corner);
            let mut colours = triangle.iter().filter_map(colour);
            if let (Some(a), Some(b), Some(c)) = (corners.next(), corners.next(), corners.next()) {
                let first = colours.next();
                let flat = first.filter(|first| colours.all(|other| other == *first));
                self.triangle(a, (b, c), flat);
            }
        }
    }

    /// Draws one triangle; `flat` is its colour when its corners have the same.
    fn triangle(&mut self, a: Corner, (mut b, mut c): (Corner, Corner), flat: Option<[u8; 4]>) {
        let base = Edge::new(a.pos, b.pos);
        let mut area = base.value(base.row(c.pos[1]), c.pos[0]);
        if area < 0.0 {
            (b, c) = (c, b);
            area = -area;
        }
        if area <= 0.0 || !area.is_finite() {
            return;
        }
        let bound = |axis: usize, limit: u32| {
            let (a, b, c) = (a.pos[axis], b.pos[axis], c.pos[axis]);
            pixels_of(a.min(b).min(c), a.max(b).max(c), limit)
        };
        let (columns, rows) = (bound(0, self.width), bound(1, self.height));
        let flat = flat.filter(|_| area >= FLAT_AREA);
        let sides = [(b, c), (c, a), (a, b)].map(|(from, to)| Edge::new(from.pos, to.pos));
        #[expect(clippy::cast_precision_loss, reason = "pixel coordinates of a small canvas")]
        let centre = |at: u32| at as f32 + 0.5;
        for y in rows {
            let row = sides.map(|side| side.row(centre(y)));
            let columns = if columns.len() > FEW_COLUMNS {
                within([a.pos, b.pos, c.pos], y, columns.clone())
            } else {
                columns.clone()
            };
            let weights = |x: u32| -> [f32; 3] {
                let x = centre(x);
                std::array::from_fn(|at| sides[at].value(row[at], x))
            };
            let has = |weights: [f32; 3]| {
                sides.iter().zip(weights).all(|(side, weight)| side.has(weight))
            };
            if let Some(colour) = flat {
                // Each edge function only grows or only falls along a row, so what lies in the
                // triangle is one run.
                let mut columns = columns;
                let start = columns.find(|x| has(weights(*x)));
                let end = columns.rfind(|x| has(weights(*x))).or(start);
                if let (Some(start), Some(end)) = (start, end) {
                    fill(self.row(y, start..end + 1), colour);
                }
                continue;
            }
            for (x, pixel) in columns.clone().zip(self.row(y, columns)) {
                let weights = weights(x);
                if !has(weights) {
                    continue;
                }
                let [wa, wb, wc] = weights;
                blend(
                    pixel,
                    std::array::from_fn(|channel| {
                        (a.colour[channel] * wa + b.colour[channel] * wb + c.colour[channel] * wc)
                            / area
                    }),
                );
            }
        }
    }
}

/// The pixels from `low` to `high` that lie before `limit`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a cast ends at the type's bounds, and the limit follows"
)]
fn pixels_of(low: f32, high: f32, limit: u32) -> Range<u32> {
    // `f32::floor` and `f32::ceil` are calls on a processor that is only known to be 64 bit.
    let whole = high as u32;
    let end = whole.saturating_add(u32::from(high > whole as f32));
    (low as u32).min(limit)..end.min(limit)
}

/// Blends the straight colour `colour` over `pixels` (module doc).
fn fill(pixels: &mut [[u8; 4]], colour: [u8; 4]) {
    let alpha = u32::from(colour[3]);
    let left = 255 - alpha;
    let mut over = colour.map(|channel| u32::from(channel) * alpha);
    over[3] = alpha * 255;
    for pixel in pixels {
        *pixel = std::array::from_fn(|at| nearest(over[at] + u32::from(pixel[at]) * left));
    }
}

/// `of` 255ths of 255 as the nearest byte, for up to 255 times 255.
const fn nearest(of: u32) -> u8 {
    #[expect(clippy::cast_possible_truncation, reason = "at most 255")]
    let byte = (((of + 128) * 257) >> 16) as u8;
    byte
}

/// Blends a straight colour over `pixel`.
fn blend(pixel: &mut [u8; 4], colour: [f32; 4]) {
    let alpha = (colour[3] / 255.0).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let over = [colour[0] * alpha, colour[1] * alpha, colour[2] * alpha, colour[3]];
    *pixel = std::array::from_fn(|at| to_byte(over[at] + f32::from(pixel[at]) * (1.0 - alpha)));
}

/// The nearest whole number, a half up, within a byte. `f32::round` is a call on a processor that
/// is only known to be 64 bit.
fn to_byte(value: f32) -> u8 {
    let value = value.clamp(0.0, 255.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 before the cast"
    )]
    let whole = value as u8;
    whole + u8::from(value - f32::from(whole) >= 0.5)
}

#[cfg(test)]
mod tests;
