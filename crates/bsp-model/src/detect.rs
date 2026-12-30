//! The data the HUD detectors share (rule `detect`, DT-04): colour classes, HUD regions and the
//! per-class bit masks a region is reduced to.
//!
//! One reduction, two implementations: the GPU pass in `bsp-gpu` runs it inside the conversion
//! pass at the detector rate; [`reduce`] here is the CPU reference with the same semantics, used
//! by the evaluation on decoded clips (`tools/detect-eval`), by tests, and by `bsp-gpu`'s test that
//! checks the shader against it. The rules in `bsp-detect` read only [`ClassMasks`], so they run
//! the same on both.
//!
//! Semantics, exact on both sides:
//! 1. The region's rectangle in frame fractions maps to the pixel box `[floor(x*W), floor((x+w)*W))`
//!    and likewise for rows.
//! 2. The box splits into a grid of `grid_w * grid_h` cells; cell `i` covers source columns
//!    `[x0 + floor(i*bw/grid_w), x0 + floor((i+1)*bw/grid_w))` (at least one column), likewise rows.
//! 3. A cell's colour is the mean of its pixels per channel, 0 to 255 as `f32`.
//! 4. Features per cell: `r, g, b, max(r,g,b), min(r,g,b)`. A class holds when every constraint
//!    `w . features > threshold` holds.
//! 5. The masks store one bit per cell and class: class-major, then row-major; each row padded to
//!    whole `u32` words; cell `x` is bit `x % 32` of word `x / 32`.
//! 6. A class with a [`Contrast`] holds only where the cell also stands out against the ground
//!    above and below it, whatever the colours are: HUD text is a thin line of cells on ground
//!    that goes on above and below the line. The two reference blocks of the cell `(cx, cy)` are
//!    the cells of the columns `cx - reach ..= cx + reach` (clipped to the grid) in the rows
//!    `cy - skip - rows .. cy - skip` and `cy + skip + 1 ..= cy + skip + rows`; a block's sum and
//!    pixel count are the sums of its cells' sums and pixel counts. The cell differs from a block
//!    when, for at least one channel, `|cell_sum * block_count - block_sum * cell_count| >
//!    threshold * cell_count * block_count`, which says in exact integers that the two means are
//!    more than `threshold` apart. The cell stands out when it differs from both blocks; a block
//!    with a row outside the grid, or without a pixel, fails it.

use serde::{Deserialize, Serialize};

use crate::time::Timestamp;

/// At most this many classes per profile and constraints per class (the shader's fixed buffers).
pub const MAX_CLASSES: usize = 8;
pub const MAX_CONSTRAINTS: usize = 4;

/// `weights . [r, g, b, max, min] > threshold`, all on the 0 to 255 scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Constraint {
    pub weights: [i16; 5],
    pub threshold: i16,
}

impl Constraint {
    fn holds(self, f: [f32; 5]) -> bool {
        let dot: f32 = self.weights.iter().zip(f).map(|(w, v)| f32::from(*w) * v).sum();
        dot > f32::from(self.threshold)
    }
}

/// Local contrast (rule 6 of the module doc): the cell against a block of cells above it and one
/// below it, each `rows` rows high and `2 * reach + 1` columns wide, `skip` rows away.
///
/// `skip` is at least the height of the text the class should find, so that a block never lies
/// on the text line of its own cell. A cell on one side of an edge in the picture is like the
/// block on its side and fails; a cell of a line thinner than `2 * skip` rows passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contrast {
    /// Rows between the cell and each block.
    pub skip: u8,
    /// Rows per block, 1 to [`Contrast::MAX_ROWS`].
    pub rows: u8,
    /// Columns a block reaches left and right of the cell's, at most [`Contrast::MAX_REACH`].
    pub reach: u8,
    /// The least difference of the means, 0 to 255, in one channel.
    pub threshold: u8,
}

impl Contrast {
    /// Our own bounds: they hold a block to 72 cells, which the GPU pass sums per cell.
    pub const MAX_ROWS: u8 = 8;
    pub const MAX_REACH: u8 = 4;

    /// Whether the block's size is within the bounds.
    pub const fn in_bounds(self) -> bool {
        self.rows >= 1 && self.rows <= Self::MAX_ROWS && self.reach <= Self::MAX_REACH
    }

    /// Cells per block at most.
    pub const fn block_cells(self) -> u32 {
        (2 * self.reach as u32 + 1) * self.rows as u32
    }

    /// Rule 6 for the cell `(cx, cy)` of `cells`, a grid `grid_w` cells wide in row order.
    fn holds(self, cells: &[Option<CellSum>], grid_w: u16, cx: u16, cy: u16) -> bool {
        let width = usize::from(grid_w.max(1));
        let Some(Some(cell)) = cells.get(usize::from(cy) * width + usize::from(cx)) else {
            return false;
        };
        let grid_h = cells.len() / width;
        let (skip, rows) = (usize::from(self.skip), usize::from(self.rows));
        let above = usize::from(cy).checked_sub(skip + rows);
        let below = usize::from(cy) + skip + 1;
        let (Some(above), true) = (above, below + rows <= grid_h) else { return false };
        let left = usize::from(cx).saturating_sub(usize::from(self.reach));
        let right = (usize::from(cx) + usize::from(self.reach)).min(width - 1);
        [above, below].into_iter().all(|top| {
            let mut block = CellSum::default();
            for row in top..top + rows {
                let found = cells.get(row * width + left..=row * width + right);
                for other in found.into_iter().flatten().flatten() {
                    block.count += other.count;
                    for (acc, channel) in block.sum.iter_mut().zip(other.sum) {
                        *acc += channel;
                    }
                }
            }
            block.count > 0 && cell.differs(&block, self.threshold)
        })
    }
}

/// The byte sums of a cell's or a block's pixels per channel (R, G, B), and how many pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CellSum {
    sum: [u64; 3],
    count: u64,
}

impl CellSum {
    #[expect(clippy::cast_precision_loss, reason = "sums of at most a few thousand bytes")]
    fn mean(&self) -> [f32; 3] {
        self.sum.map(|acc| acc as f32 / self.count as f32)
    }

    /// Whether the two means are more than `threshold` apart in a channel (rule 6).
    fn differs(&self, block: &Self, threshold: u8) -> bool {
        let limit = u64::from(threshold) * self.count * block.count;
        self.sum
            .iter()
            .zip(block.sum)
            .any(|(cell, other)| (cell * block.count).abs_diff(other * self.count) > limit)
    }
}

/// A named colour class: every constraint must hold, and its contrast when it has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColourClass {
    pub name: String,
    pub constraints: Vec<Constraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<Contrast>,
}

impl ColourClass {
    pub fn matches(&self, r: f32, g: f32, b: f32) -> bool {
        let f = [r, g, b, r.max(g).max(b), r.min(g).min(b)];
        self.constraints.iter().all(|c| c.holds(f))
    }
}

/// A HUD region in fractions of the frame, reduced to a grid of cells.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionSpec {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub grid_w: u16,
    pub grid_h: u16,
}

impl RegionSpec {
    /// The pixel box `(x0, y0, x1, y1)` of the region in a `width * height` frame, clamped to
    /// the frame (rule 1 of the module doc).
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the frame first"
    )]
    #[expect(clippy::cast_precision_loss, reason = "frame sizes stay far below 2^24")]
    pub fn pixel_box(&self, width: u32, height: u32) -> (u32, u32, u32, u32) {
        let at = |frac: f32, size: u32| (frac.clamp(0.0, 1.0) * size as f32).floor() as u32;
        let (x0, x1) = (at(self.x, width), at(self.x + self.w, width));
        let (y0, y1) = (at(self.y, height), at(self.y + self.h, height));
        (x0, y0, x1.max(x0), y1.max(y0))
    }
}

/// One bit per cell and class (rule 5 of the module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassMasks {
    grid_w: u16,
    grid_h: u16,
    classes: u8,
    words: Vec<u32>,
}

impl ClassMasks {
    pub fn new(grid_w: u16, grid_h: u16, classes: u8) -> Self {
        let len = usize::from(classes) * usize::from(grid_h) * Self::words_per_row_of(grid_w);
        Self { grid_w, grid_h, classes, words: vec![0; len] }
    }

    const fn words_per_row_of(grid_w: u16) -> usize {
        (grid_w as usize).div_ceil(32)
    }

    pub const fn grid_w(&self) -> u16 {
        self.grid_w
    }

    pub const fn grid_h(&self) -> u16 {
        self.grid_h
    }

    pub const fn classes(&self) -> u8 {
        self.classes
    }

    pub const fn words_per_row(&self) -> usize {
        Self::words_per_row_of(self.grid_w)
    }

    /// All words, in the layout of rule 5; the GPU read-back copies into this.
    pub fn words_mut(&mut self) -> &mut [u32] {
        &mut self.words
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }

    fn row_start(&self, class: u8, y: u16) -> usize {
        (usize::from(class) * usize::from(self.grid_h) + usize::from(y)) * self.words_per_row()
    }

    /// The words of one row of one class; empty when out of range.
    pub fn row(&self, class: u8, y: u16) -> &[u32] {
        if class >= self.classes || y >= self.grid_h {
            return &[];
        }
        let start = self.row_start(class, y);
        self.words.get(start..start + self.words_per_row()).unwrap_or(&[])
    }

    pub fn get(&self, class: u8, x: u16, y: u16) -> bool {
        if x >= self.grid_w {
            return false;
        }
        self.row(class, y).get(usize::from(x / 32)).is_some_and(|w| w >> (x % 32) & 1 == 1)
    }

    pub fn set(&mut self, class: u8, x: u16, y: u16) {
        if class >= self.classes || x >= self.grid_w || y >= self.grid_h {
            return;
        }
        let i = self.row_start(class, y) + usize::from(x / 32);
        if let Some(w) = self.words.get_mut(i) {
            *w |= 1 << (x % 32);
        }
    }

    /// Cells of `class` set in row `y`.
    pub fn row_count(&self, class: u8, y: u16) -> u32 {
        self.row(class, y).iter().map(|w| w.count_ones()).sum()
    }

    fn unset(&mut self, class: u8, x: u16, y: u16) {
        if class >= self.classes || x >= self.grid_w || y >= self.grid_h {
            return;
        }
        let i = self.row_start(class, y) + usize::from(x / 32);
        if let Some(w) = self.words.get_mut(i) {
            *w &= !(1 << (x % 32));
        }
    }

    pub fn clear(&mut self) {
        self.words.fill(0);
    }
}

/// One of the two numbers a game prints side by side, as a detector read it off the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Count {
    pub value: u8,
    /// The first frame that showed it.
    pub since: Timestamp,
    /// The last frame that showed the number before it, so the change lies between the two;
    /// `None` for the first number read.
    pub before: Option<Timestamp>,
}

/// Both numbers at one moment (`bsp_detect::counts`): what they count is their game's to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub left: Count,
    pub right: Count,
}

/// How the bytes of a frame are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelLayout {
    /// 4 bytes per pixel, B G R A (the captured frame).
    Bgra8,
    /// 3 bytes per pixel, R G B (a decoded clip from `ffmpeg -pix_fmt rgb24`).
    Rgb8,
}

/// A frame in CPU memory.
#[derive(Clone, Copy, Debug)]
pub struct FrameView<'a> {
    pub width: u32,
    pub height: u32,
    /// Bytes per row.
    pub stride: usize,
    pub layout: PixelLayout,
    pub data: &'a [u8],
}

/// The CPU reference of the reduction (module doc, rules 1 to 6), written into `out`, which must
/// have the region's grid and `classes.len()` classes. Cells outside the frame's data stay clear.
pub fn reduce(
    frame: FrameView<'_>,
    region: &RegionSpec,
    classes: &[ColourClass],
    out: &mut ClassMasks,
) {
    out.clear();
    let (x0, y0, x1, y1) = region.pixel_box(frame.width, frame.height);
    let (bw, bh) = (x1 - x0, y1 - y0);
    if bw == 0 || bh == 0 || region.grid_w == 0 || region.grid_h == 0 {
        return;
    }
    let bpp = match frame.layout {
        PixelLayout::Bgra8 => 4,
        PixelLayout::Rgb8 => 3,
    };
    let edge = |i: u32, n: u16, len: u32| i * len / u32::from(n);
    // The cells' sums are kept only for classes with a contrast, which compare cells.
    let with_contrast = classes.iter().any(|class| class.contrast.is_some());
    let cell_count = usize::from(region.grid_w) * usize::from(region.grid_h);
    let mut sums = Vec::with_capacity(if with_contrast { cell_count } else { 0 });
    for cy in 0..region.grid_h {
        let ry0 = y0 + edge(u32::from(cy), region.grid_h, bh);
        let ry1 = (y0 + edge(u32::from(cy) + 1, region.grid_h, bh)).max(ry0 + 1);
        for cx in 0..region.grid_w {
            let rx0 = x0 + edge(u32::from(cx), region.grid_w, bw);
            let rx1 = (x0 + edge(u32::from(cx) + 1, region.grid_w, bw)).max(rx0 + 1);
            let cell = cell_sum(frame, bpp, (rx0, ry0, rx1, ry1));
            if with_contrast {
                sums.push(cell);
            }
            let Some([r, g, b]) = cell.map(|cell| cell.mean()) else { continue };
            for (k, class) in (0_u8..).zip(classes) {
                if class.matches(r, g, b) {
                    out.set(k, cx, cy);
                }
            }
        }
    }
    for (k, class) in (0_u8..).zip(classes) {
        let Some(contrast) = class.contrast else { continue };
        for cy in 0..region.grid_h {
            for cx in 0..region.grid_w {
                if out.get(k, cx, cy) && !contrast.holds(&sums, region.grid_w, cx, cy) {
                    out.unset(k, cx, cy);
                }
            }
        }
    }
}

/// The byte sums of the pixels of `cell`; `None` when one lies outside the frame's data.
fn cell_sum(frame: FrameView<'_>, bpp: usize, cell: (u32, u32, u32, u32)) -> Option<CellSum> {
    let (left, top, right, bottom) = cell;
    let mut sum = [0_u64; 3];
    let mut count = 0_u64;
    for row in top..bottom {
        let row_start = usize::try_from(row).ok()? * frame.stride;
        for col in left..right {
            let at = row_start + usize::try_from(col).ok()? * bpp;
            let &[c0, c1, c2] = frame.data.get(at..at + 3)? else { return None };
            let rgb = match frame.layout {
                PixelLayout::Bgra8 => [c2, c1, c0],
                PixelLayout::Rgb8 => [c0, c1, c2],
            };
            for (acc, channel) in sum.iter_mut().zip(rgb) {
                *acc += u64::from(channel);
            }
            count += 1;
        }
    }
    (count > 0).then_some(CellSum { sum, count })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crimson() -> ColourClass {
        ColourClass {
            name: "enemy".to_owned(),
            contrast: None,
            constraints: vec![
                Constraint { weights: [1, 0, 0, 0, 0], threshold: 140 },
                Constraint { weights: [0, -1, 0, 0, 0], threshold: -80 },
                Constraint { weights: [0, 0, -1, 0, 0], threshold: -120 },
                Constraint { weights: [1, -1, 0, 0, 0], threshold: 100 },
            ],
        }
    }

    fn white() -> ColourClass {
        ColourClass {
            name: "text".to_owned(),
            contrast: None,
            constraints: vec![
                Constraint { weights: [0, 0, 0, 0, 1], threshold: 200 },
                Constraint { weights: [0, 0, 0, -1, 1], threshold: -35 },
            ],
        }
    }

    #[test]
    fn reduce_marks_the_cells_of_a_painted_block_in_bgra_and_rgb() {
        // 64x32 frame, black, with a red block in columns 32..48 and a white block in 8..16.
        let (width, height) = (64_usize, 32_usize);
        let mut bgra = vec![0_u8; width * height * 4];
        let mut rgb = vec![0_u8; width * height * 3];
        for y in 0..height {
            for x in 0..width {
                let (r, g, b) = if (32..48).contains(&x) {
                    (220, 20, 30)
                } else if (8..16).contains(&x) {
                    (250, 250, 250)
                } else {
                    (0, 0, 0)
                };
                bgra[(y * width + x) * 4..][..4].copy_from_slice(&[b, g, r, 255]);
                rgb[(y * width + x) * 3..][..3].copy_from_slice(&[r, g, b]);
            }
        }
        let region = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, grid_w: 8, grid_h: 4 };
        let classes = [white(), crimson()];
        for (layout, data, bpp) in [(PixelLayout::Bgra8, &bgra, 4), (PixelLayout::Rgb8, &rgb, 3)] {
            let frame = FrameView { width: 64, height: 32, stride: width * bpp, layout, data };
            let mut masks = ClassMasks::new(8, 4, 2);
            reduce(frame, &region, &classes, &mut masks);
            for y in 0..4 {
                assert_eq!(masks.row_count(0, y), 1, "white row {y}");
                assert!(masks.get(0, 1, y));
                assert_eq!(masks.row_count(1, y), 2, "red row {y}");
                assert!(masks.get(1, 4, y) && masks.get(1, 5, y));
            }
        }
    }

    /// A grey 16 x 14 frame of one pixel per cell: `ground` with the rows of `lines` in their
    /// greys from column 2 to 9, reduced with one class of any colour and the contrast
    /// `(skip 1, rows 2, reach 1, threshold 48)`.
    fn standing_out(ground: u8, lines: &[(usize, u8)]) -> ClassMasks {
        let (width, height) = (16_usize, 14_usize);
        let mut rgb = vec![ground; width * height * 3];
        for &(row, grey) in lines {
            rgb[(row * width + 2) * 3..(row * width + 10) * 3].fill(grey);
        }
        let contrast = Contrast { skip: 1, rows: 2, reach: 1, threshold: 48 };
        let ink =
            ColourClass { name: "ink".to_owned(), constraints: vec![], contrast: Some(contrast) };
        let region = RegionSpec { x: 0.0, y: 0.0, w: 1.0, h: 1.0, grid_w: 16, grid_h: 14 };
        let frame = FrameView {
            width: 16,
            height: 14,
            stride: width * 3,
            layout: PixelLayout::Rgb8,
            data: &rgb,
        };
        let mut masks = ClassMasks::new(16, 14, 1);
        reduce(frame, &region, &[ink], &mut masks);
        masks
    }

    fn cells(masks: &ClassMasks) -> u32 {
        (0..masks.grid_h()).map(|y| masks.row_count(0, y)).sum()
    }

    #[test]
    fn a_contrast_class_holds_where_a_cell_differs_from_the_ground_above_and_below() {
        // A line of one row, 60 above the ground: its 8 cells and nothing else, on dark ground
        // and, with the line darker, on bright ground.
        for (ground, grey) in [(40, 100), (200, 140)] {
            let masks = standing_out(ground, &[(6, grey)]);
            assert_eq!((masks.row_count(0, 6), cells(&masks)), (8, 8), "{grey} on {ground}");
            assert!(masks.get(0, 2, 6) && masks.get(0, 9, 6) && !masks.get(0, 1, 6));
        }
        // The means must be more than the threshold apart: exactly 48 is not.
        assert_eq!(cells(&standing_out(40, &[(6, 88)])), 0);
        assert_eq!(cells(&standing_out(40, &[(6, 89)])), 8);
        // Even ground of any grey has no cell that stands out.
        assert_eq!(cells(&standing_out(40, &[])) + cells(&standing_out(255, &[])), 0);
    }

    #[test]
    fn a_contrast_class_needs_both_blocks_inside_the_grid_and_ground_in_both() {
        // Rows 0 to 2 have no block above them, rows 11 to 13 none below.
        assert_eq!(cells(&standing_out(40, &[(2, 100)])), 0);
        assert_eq!(cells(&standing_out(40, &[(11, 100)])), 0);
        assert_eq!(cells(&standing_out(40, &[(3, 100), (10, 100)])), 16);
        // A lit area four rows high: each of its cells has a block that lies in the area, at
        // least half of it (a corner cell: 100 against a mean of 80 below it).
        let area = [(6, 100), (7, 100), (8, 100), (9, 100)];
        assert_eq!(cells(&standing_out(40, &area)), 0);
        // The block skips the row next to the cell: a line two rows thick stands out whole.
        assert_eq!(cells(&standing_out(40, &[(6, 100), (7, 100)])), 16);
    }

    #[test]
    fn masks_pad_rows_to_words_and_ignore_out_of_range() {
        let mut m = ClassMasks::new(40, 2, 2);
        assert_eq!(m.words_per_row(), 2);
        m.set(1, 39, 1);
        m.set(2, 0, 0);
        m.set(0, 40, 0);
        assert!(m.get(1, 39, 1));
        assert_eq!(m.words().iter().map(|w| w.count_ones()).sum::<u32>(), 1);
        assert_eq!(m.row(5, 0).len(), 0);
    }
}
