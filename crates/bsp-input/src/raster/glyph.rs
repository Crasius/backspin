//! The cap labels of an export: text from the look's face, rasterised into a [`Canvas`].
//!
//! The editor draws the labels as egui text; an export has no egui, so it draws the same face
//! here. The face's bytes come from the caller: the app's Inter variable font
//! (`crates/ui-theme/assets/fonts/`), or the file of one of Windows' own faces
//! ([`crate::look::font_file`]), with Inter where this PC lacks it. `skrifa`, the font reader
//! egui itself uses, gives each glyph's outline at the look's weight, and a small coverage
//! rasteriser of our own fills it.
//!
//! - **Placement.** A label is centred on its box's centre: horizontally by the sum of its
//!   glyphs' advances, vertically by the face's capital height, as the editor places it. A label
//!   wider than its box is drawn smaller to fit. No kerning and no shaping: a cap holds a letter
//!   or a short word. That the editor's text and this one agree to a fraction of a pixel is
//!   \[untested\].
//! - **Rows.** A label shows only in its rows ([`Label::clip_y`]), with the row a cut crosses
//!   weighted by the share of it that shows: the two colours of a label a fill line crosses
//!   meet without a gap or a doubled row.
//! - **Figures.** A percent is drawn with every digit in a slot as wide as the face's widest
//!   digit ([`Label::tabular`]), so the number does not shake while the depth changes.
//! - **Cache.** One coverage bitmap per glyph, size (in quarter pixels) and weight, at most
//!   [`MAX_GLYPHS`]; a full cache is emptied whole. A keyboard part uses a few dozen.
//! - **Bad input never panics.** A font that cannot be read is a [`GlyphError`]; a character the
//!   face does not have is left out.

use std::collections::HashMap;

use std::fmt::Write as _;

use skrifa::instance::{Location, Size};
use skrifa::metrics::GlyphMetrics;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use super::Canvas;
use crate::keys::Layout;
use crate::mesh::CapsMesh;

/// The glyph bitmaps the cache holds at most.
pub const MAX_GLYPHS: usize = 512;
/// The smallest text drawn, in pixels; a label that would have to shrink below is left out.
const MIN_TEXT_PX: f32 = 4.0;
/// The share of the face's size its capitals are high when the face does not say.
const CAP_HEIGHT: f32 = 0.72;

/// The font could not be read.
#[derive(Debug, thiserror::Error)]
#[error("the label font could not be read")]
pub struct GlyphError;

/// One text to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Label<'a> {
    pub text: &'a str,
    /// The point the text's capitals are centred on, in canvas pixels.
    pub centre: [f32; 2],
    pub text_px: f32,
    /// The room the text has; a longer one is drawn smaller.
    pub max_width: f32,
    /// The place on the face's weight axis ([`crate::look::label_weight`]).
    pub weight: u16,
    /// Straight RGBA.
    pub colour: [u8; 4],
    /// The rows the text shows in, top and bottom, in canvas pixels ([`Label::EVERY_ROW`] for
    /// all of it).
    pub clip_y: [f32; 2],
    /// Every digit takes the width of the widest (module doc, Figures).
    pub tabular: bool,
}

impl Label<'_> {
    /// The rows of a label that is not cut.
    pub const EVERY_ROW: [f32; 2] = [f32::NEG_INFINITY, f32::INFINITY];
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    glyph: u32,
    /// The text size in quarter pixels.
    quarter_px: u32,
    weight: u16,
}

/// A glyph's coverage: `width` by `height` bytes whose top left corner lies `left` right of the
/// pen and `top` below the baseline (negative is above).
struct Bitmap {
    left: i32,
    top: i32,
    width: usize,
    coverage: Vec<u8>,
}

/// Rasterises labels and keeps their glyphs (module doc).
pub struct GlyphCache {
    font: Vec<u8>,
    glyphs: HashMap<GlyphKey, Bitmap>,
    /// The text of a percent while it is drawn.
    percent: String,
}

/// The advance of the face's widest digit.
fn digit_advance(font: &FontRef<'_>, metrics: &GlyphMetrics<'_>) -> f32 {
    let digits = ('0'..='9').filter_map(|digit| metrics.advance_width(font.charmap().map(digit)?));
    digits.fold(0.0, f32::max)
}

/// The room `ch` takes, given its own advance and the digits' slot.
fn slot(ch: char, own: f32, digit: Option<f32>) -> f32 {
    digit.filter(|_| ch.is_ascii_digit()).unwrap_or(own)
}

/// Collects a glyph's outline as straight lines, in pixels with y up.
#[derive(Default)]
struct Outline {
    lines: Vec<([f32; 2], [f32; 2])>,
    start: [f32; 2],
    at: [f32; 2],
    /// Pieces per curve.
    pieces: u16,
}

impl Outline {
    fn line(&mut self, to: [f32; 2]) {
        self.lines.push((self.at, to));
        self.at = to;
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        (self.start, self.at) = ([x, y], [x, y]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line([x, y]);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let from = self.at;
        for step in 1..=self.pieces {
            let t = f32::from(step) / f32::from(self.pieces);
            let s = 1.0 - t;
            let axis = |a: f32, c: f32, b: f32| s * s * a + 2.0 * s * t * c + t * t * b;
            self.line([axis(from[0], cx0, x), axis(from[1], cy0, y)]);
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let from = self.at;
        for step in 1..=self.pieces {
            let t = f32::from(step) / f32::from(self.pieces);
            let s = 1.0 - t;
            let axis = |a: f32, c0: f32, c1: f32, b: f32| {
                s * s * s * a + 3.0 * s * s * t * c0 + 3.0 * s * t * t * c1 + t * t * t * b
            };
            self.line([axis(from[0], cx0, cx1, x), axis(from[1], cy0, cy1, y)]);
        }
    }

    #[expect(clippy::float_cmp, reason = "exactly the contour's first point, as the font gave it")]
    fn close(&mut self) {
        if self.at != self.start {
            self.line(self.start);
        }
    }
}

/// Adds the signed area the line from `from` to `to` covers to `sums`, a `width` wide grid of
/// area differences (the accumulation rasteriser of font-rs): summed along the grid they give
/// each pixel's coverage. Cells outside the grid are left out.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel coordinates of a glyph bitmap, a few hundred at most, checked on access"
)]
fn cover(sums: &mut [f32], width: usize, from: [f32; 2], to: [f32; 2]) {
    if (from[1] - to[1]).abs() <= f32::EPSILON {
        return;
    }
    let (direction, top, bottom) = if from[1] < to[1] { (1.0, from, to) } else { (-1.0, to, from) };
    let slope = (bottom[0] - top[0]) / (bottom[1] - top[1]);
    let mut x = top[0] - top[1].min(0.0) * slope;
    let rows = sums.len() / width.max(1);
    let mut add = |row: usize, column: i64, area: f32| {
        let cell = usize::try_from(column).ok().filter(|column| *column < width);
        if let Some(sum) = cell.and_then(|column| sums.get_mut(row * width + column)) {
            *sum += area;
        }
    };
    for row in top[1].max(0.0) as usize..rows.min(bottom[1].ceil().max(0.0) as usize) {
        let dy = ((row + 1) as f32).min(bottom[1]) - (row as f32).max(top[1]);
        let next = x + slope * dy;
        let area = dy * direction;
        let (x0, x1) = if x < next { (x, next) } else { (next, x) };
        let (first, last) = (x0.floor() as i64, x1.ceil() as i64);
        if last <= first + 1 {
            let middle = f32::midpoint(x, next) - x0.floor();
            add(row, first, area - area * middle);
            add(row, first + 1, area * middle);
        } else {
            let per = (x1 - x0).recip();
            let enter = x0 - x0.floor();
            let head = 0.5 * per * (1.0 - enter) * (1.0 - enter);
            let leave = x1 - x1.ceil() + 1.0;
            let tail = 0.5 * per * leave * leave;
            add(row, first, area * head);
            if last == first + 2 {
                add(row, first + 1, area * (1.0 - head - tail));
            } else {
                let second = per * (1.5 - enter);
                add(row, first + 1, area * (second - head));
                for column in first + 2..last - 1 {
                    add(row, column, area * per);
                }
                let before = second + (last - first - 3) as f32 * per;
                add(row, last - 1, area * (1.0 - before - tail));
            }
            add(row, last, area * tail);
        }
        x = next;
    }
}

/// Rasterises one glyph at `size`; `None` for a glyph without an outline (a space).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "glyph bounds in pixels, a few hundred at most"
)]
fn rasterise(
    font: &FontRef<'_>,
    glyph: GlyphId,
    size: Size,
    location: &Location,
) -> Option<Bitmap> {
    let text_px = size.ppem().unwrap_or(0.0);
    let mut outline =
        Outline { pieces: ((text_px / 8.0).ceil() as u16).clamp(3, 12), ..Outline::default() };
    let shape = font.outline_glyphs().get(glyph)?;
    shape.draw(DrawSettings::unhinted(size, location), &mut outline).ok()?;
    outline.close();
    let points = || outline.lines.iter().flat_map(|(from, to)| [*from, *to]);
    let low = points().fold([f32::INFINITY; 2], |low, p| [low[0].min(p[0]), low[1].min(p[1])]);
    let high =
        points().fold([f32::NEG_INFINITY; 2], |high, p| [high[0].max(p[0]), high[1].max(p[1])]);
    if !(low[0] <= high[0] && low[1] <= high[1]) {
        return None;
    }
    // One clear pixel around the outline; the bitmap's rows run down, the outline's y runs up.
    let (left, top) = (low[0].floor() as i32 - 1, (-high[1]).floor() as i32 - 1);
    let width = (high[0].ceil() as i32 - left + 2).max(1) as usize;
    let height = ((-low[1]).ceil() as i32 - top + 2).max(1) as usize;
    let mut sums = vec![0.0f32; width * height];
    let place = |p: [f32; 2]| [p[0] - left as f32, -p[1] - top as f32];
    for (from, to) in &outline.lines {
        cover(&mut sums, width, place(*from), place(*to));
    }
    let mut filled = 0.0f32;
    let coverage = sums
        .iter()
        .map(|sum| {
            filled += sum;
            (filled.abs().min(1.0) * 255.0).round() as u8
        })
        .collect();
    Some(Bitmap { left, top, width, coverage })
}

impl GlyphCache {
    /// A cache that draws with the font `font` (the bytes of a TrueType or OpenType file).
    pub fn new(font: Vec<u8>) -> Result<Self, GlyphError> {
        FontRef::new(&font).map_err(|_| GlyphError)?;
        Ok(Self { font, glyphs: HashMap::new(), percent: String::new() })
    }

    /// The glyph bitmaps held now.
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// The size `label` is drawn at (smaller than asked when it would not fit) and its width
    /// then, both in pixels; `None` when it cannot be drawn at all.
    pub fn fit(&self, label: &Label<'_>) -> Option<(f32, f32)> {
        let font = FontRef::new(&self.font).ok()?;
        let location = location(&font, label.weight);
        let width = |text_px: f32| {
            let metrics = font.glyph_metrics(Size::new(text_px), &location);
            let digit = label.tabular.then(|| digit_advance(&font, &metrics));
            let rooms = label.text.chars().filter_map(|ch| {
                let own = metrics.advance_width(font.charmap().map(ch)?)?;
                Some(slot(ch, own, digit))
            });
            rooms.sum::<f32>()
        };
        let mut text_px = quantised(label.text_px);
        let mut wide = width(text_px);
        if wide > label.max_width && wide > 0.0 {
            text_px = ((text_px * label.max_width / wide * 4.0).floor() / 4.0).max(0.0);
            wide = width(text_px);
        }
        (text_px >= MIN_TEXT_PX && wide > 0.0).then_some((text_px, wide))
    }

    /// Draws `label` onto `canvas`.
    pub fn draw(&mut self, canvas: &mut Canvas, label: &Label<'_>) {
        let Some((text_px, wide)) = self.fit(label) else { return };
        let Self { font, glyphs, .. } = self;
        let Ok(font) = FontRef::new(font) else { return };
        let location = location(&font, label.weight);
        let size = Size::new(text_px);
        let capitals = font.metrics(size, &location).cap_height.unwrap_or(text_px * CAP_HEIGHT);
        let metrics = font.glyph_metrics(size, &location);
        let digit = label.tabular.then(|| digit_advance(&font, &metrics));
        let baseline = (label.centre[1] + capitals / 2.0).round();
        let mut pen = label.centre[0] - wide / 2.0;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "canvas pixels and quarter pixels of a size that is at least 4"
        )]
        let (baseline, quarter_px) = (baseline as i64, (text_px * 4.0).round() as u32);
        for ch in label.text.chars() {
            let Some(glyph) = font.charmap().map(ch) else { continue };
            let Some(own) = metrics.advance_width(glyph) else { continue };
            let room = slot(ch, own, digit);
            let key = GlyphKey { glyph: glyph.to_u32(), quarter_px, weight: label.weight };
            if !glyphs.contains_key(&key) {
                if glyphs.len() >= MAX_GLYPHS {
                    glyphs.clear();
                }
                // A glyph without an outline keeps an empty bitmap, so it is asked for once.
                let bitmap = rasterise(&font, glyph, size, &location);
                let empty = Bitmap { left: 0, top: 0, width: 1, coverage: Vec::new() };
                glyphs.insert(key, bitmap.unwrap_or(empty));
            }
            if let Some(bitmap) = glyphs.get(&key) {
                // A digit sits in the middle of its slot.
                let left = pen + (room - own) / 2.0;
                #[expect(clippy::cast_possible_truncation, reason = "a canvas pixel")]
                let origin = (
                    left.round() as i64 + i64::from(bitmap.left),
                    baseline + i64::from(bitmap.top),
                );
                blit(canvas, bitmap, origin, label.colour, label.clip_y);
            }
            pen += room;
        }
    }

    /// Draws the labels of a keyboard part: each box of `caps` with its cap's text from
    /// `layout` or its percent, in its rows, at the weight of `bold`
    /// ([`crate::look::label_weight`]), the part's origin at `offset` on the canvas.
    pub fn labels(
        &mut self,
        canvas: &mut Canvas,
        caps: &CapsMesh,
        layout: &Layout,
        bold: bool,
        offset: [f32; 2],
    ) {
        let mut percent = std::mem::take(&mut self.percent);
        for label in &caps.labels {
            let Some(cap) = layout.caps.get(label.cap) else { continue };
            let text = match label.percent {
                Some(value) => {
                    percent.clear();
                    // Writing into a string does not fail.
                    if write!(percent, "{value}%").is_err() {
                        continue;
                    }
                    percent.as_str()
                }
                None => cap.label.as_str(),
            };
            self.draw(
                canvas,
                &Label {
                    text,
                    centre: [label.centre[0] + offset[0], label.centre[1] + offset[1]],
                    text_px: label.text_px,
                    max_width: label.max_width,
                    weight: crate::look::label_weight(bold),
                    colour: label.colour,
                    clip_y: label.clip_y.map(|y| y + offset[1]),
                    tabular: label.percent.is_some(),
                },
            );
        }
        self.percent = percent;
    }
}

/// A text size on the cache's grid of quarter pixels.
fn quantised(text_px: f32) -> f32 {
    (text_px.max(0.0) * 4.0).round() / 4.0
}

/// The face's place on its weight axis; a face without one has only its own weight.
fn location(font: &FontRef<'_>, weight: u16) -> Location {
    font.axes().location([("wght", f32::from(weight))])
}

/// The share of the pixel row `y` that lies in the rows `clip_y`.
fn row_share(y: u32, clip_y: [f32; 2]) -> f32 {
    let top = f32::from(u16::try_from(y).unwrap_or(u16::MAX));
    ((top + 1.0).min(clip_y[1]) - top.max(clip_y[0])).clamp(0.0, 1.0)
}

/// Blends `bitmap` in `colour` onto `canvas` with its top left corner at `origin`, in the rows
/// `clip_y`.
fn blit(
    canvas: &mut Canvas,
    bitmap: &Bitmap,
    origin: (i64, i64),
    colour: [u8; 4],
    clip_y: [f32; 2],
) {
    let [red, green, blue, alpha] = colour.map(f32::from);
    for (row, line) in bitmap.coverage.chunks_exact(bitmap.width.max(1)).enumerate() {
        let Ok(y) = u32::try_from(origin.1 + i64::try_from(row).unwrap_or(i64::MAX)) else {
            continue;
        };
        let share = row_share(y, clip_y);
        if share <= 0.0 {
            continue;
        }
        for (column, &cover) in line.iter().enumerate().filter(|(_, cover)| **cover > 0) {
            if let Ok(x) = u32::try_from(origin.0 + i64::try_from(column).unwrap_or(i64::MAX)) {
                canvas.blend(x, y, [red, green, blue, alpha * share * f32::from(cover) / 255.0]);
            }
        }
    }
}

#[cfg(test)]
#[path = "glyph_tests.rs"]
mod tests;
