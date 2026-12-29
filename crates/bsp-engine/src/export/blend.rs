//! The frame an export encodes, on the CPU: one NV12 picture in memory, filled from a decoded
//! frame and blended with the overlay's parts.
//!
//! - **Fill.** The decoder's Y plane is copied row by row; its U and V planes become the one
//!   interleaved chroma plane NV12 has. A 4:4:4 frame becomes 4:2:0 here: each chroma
//!   sample is the mean of its 2 x 2 block, rounded to the nearest code, the rule the
//!   recorder's own conversion writes 4:2:0 with, so the export of a
//!   4:4:4 clip is the picture the recorder would have made of the game. The rows are tightly
//!   packed (`width` bytes each), so the upload copies them into whatever pitch the texture maps
//!   with.
//! - **Blend.** A part's canvas holds premultiplied RGBA (`bsp_input::raster::Canvas`). Each
//!   covered pixel goes over the frame's luma, and each two by two block of the canvas over the
//!   one chroma sample under it, with the block's mean colour and mean alpha. A pixel the
//!   canvas leaves clear keeps the decoder's value exactly: nothing outside the parts changes.
//! - **Colour.** The canvas is converted with the BT.709 matrix the recorder's conversion
//!   writes (`bsp_gpu::Converter`), in the range the clip's stream names: limited (luma 16 to
//!   235, chroma 16 to 240) for every clip the recorder made, full for a file that says so.
//! - **Alignment.** A canvas stands at an even pixel and has an even size
//!   (`super::paint::Placed`), so its blocks are the frame's chroma blocks.

use bsp_input::raster::Canvas;
use bsp_media::codec::av1::Chroma;
use bsp_media::{Frame, Plane, PlaneRef};

use super::ExportError;

/// BT.709's luma weights.
const KR: f32 = 0.2126;
const KG: f32 = 0.7152;
const KB: f32 = 0.0722;
/// The divisors of the two colour differences: `2 (1 - Kb)` and `2 (1 - Kr)`.
const CB_DIVISOR: f32 = 1.8556;
const CR_DIVISOR: f32 = 1.5748;

/// How eight-bit colour maps to the stream's code values.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    /// Black, and the span from black to white.
    luma: (f32, f32),
    /// The span of a colour difference around 128.
    chroma: f32,
}

impl Range {
    const LIMITED: Self = Self { luma: (16.0, 219.0 / 255.0), chroma: 224.0 / 255.0 };
    const FULL: Self = Self { luma: (0.0, 1.0), chroma: 1.0 };
}

/// The rows of a full-size chroma plane two at a time, each cut to `width` samples: its rows of
/// 2 x 2 blocks (module doc, Fill).
fn block_rows<'a>(
    plane: &PlaneRef<'a>,
    width: usize,
) -> impl Iterator<Item = (&'a [u8], &'a [u8])> + use<'a> {
    let rows = plane.data.chunks(plane.stride).map(move |row| row.get(..width).unwrap_or(&[]));
    rows.clone().step_by(2).zip(rows.skip(1).step_by(2))
}

/// The mean of each 2 x 2 block of a block row, rounded half up (module doc, Fill).
fn block_means<'a>((upper, lower): (&'a [u8], &'a [u8])) -> impl Iterator<Item = u8> + use<'a> {
    let blocks = upper.as_chunks::<2>().0.iter().zip(lower.as_chunks::<2>().0);
    blocks.map(|(&[a, b], &[c, d])| {
        let sum = u16::from(a) + u16::from(b) + u16::from(c) + u16::from(d);
        // At most 255: the mean of four bytes.
        u8::try_from((sum + 2) / 4).unwrap_or(u8::MAX)
    })
}

/// One NV12 picture in memory (module doc).
#[derive(Clone)]
pub(crate) struct Nv12 {
    width: usize,
    height: usize,
    range: Range,
    /// `height` luma rows, then `height / 2` rows of interleaved U and V, `width` bytes each.
    data: Vec<u8>,
}

/// A value of a plane as a byte.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and clamped to 0..=255 before the cast"
)]
fn byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

impl Nv12 {
    /// A black picture of `width` by `height` pixels, both even, in the stream's range.
    pub(crate) fn new(width: usize, height: usize, full_range: bool) -> Self {
        let range = if full_range { Range::FULL } else { Range::LIMITED };
        let mut data = vec![byte(range.luma.0); width * height + width * (height / 2)];
        if let Some(chroma) = data.get_mut(width * height..) {
            chroma.fill(128);
        }
        Self { width, height, range, data }
    }

    /// Leaves the share `kept` of the picture over black.
    pub(crate) fn fade(&mut self, kept: f32) {
        // One entry per code value: a picture has millions of them and 256 answers.
        let table = |to: f32| -> Vec<u8> {
            (0..=u8::MAX).map(|value| byte((f32::from(value) - to).mul_add(kept, to))).collect()
        };
        let black = self.range.luma.0;
        let (luma, chroma) = self.planes_mut();
        for (plane, table) in [(luma, table(black)), (chroma, table(128.0))] {
            for value in plane {
                *value = table.get(usize::from(*value)).copied().unwrap_or(*value);
            }
        }
    }

    /// Copies `picture`, no larger than this one, in with its top left corner at `origin`, an
    /// even pixel.
    pub(crate) fn paste(&mut self, picture: &Self, origin: [usize; 2]) {
        let [left, top] = origin;
        let (width, wide) = (self.width.max(1), picture.width.max(1));
        let (luma, chroma) = self.planes_mut();
        for (under, over, top) in [(luma, picture.luma(), top), (chroma, picture.chroma(), top / 2)]
        {
            let rows = under.chunks_exact_mut(width).skip(top);
            for (row, source) in rows.zip(over.chunks_exact(wide)) {
                if let Some(row) = row.get_mut(left..left + wide) {
                    row.copy_from_slice(source);
                }
            }
        }
    }

    pub(crate) const fn width(&self) -> usize {
        self.width
    }

    pub(crate) const fn height(&self) -> usize {
        self.height
    }

    /// The luma rows, `width` bytes each.
    pub(crate) fn luma(&self) -> &[u8] {
        self.data.get(..self.width * self.height).unwrap_or(&[])
    }

    /// The chroma rows: `height / 2` of them, U and V interleaved, `width` bytes each.
    pub(crate) fn chroma(&self) -> &[u8] {
        self.data.get(self.width * self.height..).unwrap_or(&[])
    }

    /// The luma rows and the chroma rows, to be filled: the scaler writes its picture here.
    pub(crate) fn planes_mut(&mut self) -> (&mut [u8], &mut [u8]) {
        self.data.split_at_mut(self.width * self.height)
    }

    /// Sets every luma value from its pixel's place; for the tests' pattern clips.
    #[cfg(test)]
    pub(crate) fn write_luma(&mut self, mut value: impl FnMut(usize, usize) -> u8) {
        let width = self.width;
        let luma = self.data.iter_mut().take(width * self.height);
        for (at, luma) in luma.enumerate() {
            *luma = value(at % width, at / width);
        }
    }

    /// Copies `frame` in: an eight-bit 4:2:0 or 4:4:4 frame of this picture's size (module doc,
    /// Fill).
    pub(crate) fn fill(&mut self, frame: &Frame) -> Result<(), ExportError> {
        let plane = |plane: Plane| frame.plane(plane).ok_or(ExportError::Picture("its planes"));
        let (y, u, v) = (plane(Plane::Y)?, plane(Plane::U)?, plane(Plane::V)?);
        let (width, height) = (self.width, self.height);
        let full_chroma = match frame.chroma() {
            Chroma::Yuv420 => false,
            Chroma::Yuv444 => true,
            _ => return Err(ExportError::Picture("4:2:0 or 4:4:4 chroma")),
        };
        let (chroma_width, chroma_height) =
            if full_chroma { (width, height) } else { (width / 2, height / 2) };
        let fits = |plane: &PlaneRef<'_>, width: usize, height: usize| {
            plane.width >= width
                && plane.height >= height
                && plane.stride >= width
                && plane.data.len() >= plane.stride * (height.max(1) - 1) + width
        };
        if frame.bit_depth() != 8
            || !fits(&y, width, height)
            || !fits(&u, chroma_width, chroma_height)
            || !fits(&v, chroma_width, chroma_height)
        {
            return Err(ExportError::Picture("its size"));
        }
        let (luma, chroma) = self.data.split_at_mut(width * height);
        for (row, source) in luma.chunks_exact_mut(width).zip(y.data.chunks(y.stride)) {
            if let Some(source) = source.get(..width) {
                row.copy_from_slice(source);
            }
        }
        if full_chroma {
            let sources = block_rows(&u, width).zip(block_rows(&v, width));
            for (row, (u, v)) in chroma.chunks_exact_mut(width).zip(sources) {
                let pairs = row.as_chunks_mut::<2>().0.iter_mut();
                for ((pair, u), v) in pairs.zip(block_means(u)).zip(block_means(v)) {
                    *pair = [u, v];
                }
            }
        } else {
            let sources = u.data.chunks(u.stride).zip(v.data.chunks(v.stride));
            for (row, (u, v)) in chroma.chunks_exact_mut(width).zip(sources) {
                for ((pair, u), v) in row.as_chunks_mut::<2>().0.iter_mut().zip(u).zip(v) {
                    *pair = [*u, *v];
                }
            }
        }
        Ok(())
    }

    /// Blends `canvas` over the picture with its top left corner at `origin`, an even pixel
    /// (module doc). What lies outside the picture is cut.
    pub(crate) fn blend(&mut self, canvas: &Canvas, origin: [u32; 2]) {
        self.blend_pixels(canvas.pixels(), [canvas.width(), canvas.height()], origin);
    }

    /// [`Self::blend`] for premultiplied RGBA `pixels` of `size`, both sides even.
    pub(crate) fn blend_pixels(&mut self, pixels: &[u8], size: [u32; 2], origin: [u32; 2]) {
        let [cols, rows] = size.map(|side| side as usize);
        let [left, top] = origin.map(|at| at as usize);
        let range = self.range;
        let (width, height) = (self.width, self.height);
        let cols = cols.min(width.saturating_sub(left));
        let rows = rows.min(height.saturating_sub(top));
        if cols == 0 || rows == 0 {
            return;
        }
        let stride = size[0] as usize * 4;
        let (luma, chroma) = self.data.split_at_mut(width * height);
        let lines = pixels.chunks_exact(stride).take(rows);
        for (line, under) in lines.zip(luma.chunks_exact_mut(width).skip(top)) {
            let under = under.iter_mut().skip(left);
            for (pixel, under) in line.as_chunks::<4>().0.iter().take(cols).zip(under) {
                let &[red, green, blue, alpha] = pixel;
                if alpha == 0 {
                    continue;
                }
                let [red, green, blue, alpha] = [red, green, blue, alpha].map(f32::from);
                let over = range.luma.0 * alpha / 255.0
                    + range.luma.1 * (KR * red + KG * green + KB * blue);
                *under = byte(over + f32::from(*under) * (255.0 - alpha) / 255.0);
            }
        }
        let pairs = pixels.chunks_exact(stride * 2).take(rows / 2);
        for (pair, under) in pairs.zip(chroma.chunks_exact_mut(width).skip(top / 2)) {
            let (upper, lower) = pair.split_at(stride);
            let blocks = upper.as_chunks::<8>().0.iter().zip(lower.as_chunks::<8>().0);
            let under = under.as_chunks_mut::<2>().0.iter_mut().skip(left / 2);
            for ((upper, lower), under) in blocks.take(cols / 2).zip(under) {
                let mut sum = [0.0f32; 4];
                for pixel in upper.as_chunks::<4>().0.iter().chain(lower.as_chunks::<4>().0) {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += f32::from(*value);
                    }
                }
                let [red, green, blue, alpha] = sum.map(|sum| sum / 4.0);
                if alpha <= 0.0 {
                    continue;
                }
                let luma = KR * red + KG * green + KB * blue;
                let over = [(blue - luma) / CB_DIVISOR, (red - luma) / CR_DIVISOR]
                    .map(|difference| 128.0 * alpha / 255.0 + range.chroma * difference);
                for (under, over) in under.iter_mut().zip(over) {
                    *under = byte(over + f32::from(*under) * (255.0 - alpha) / 255.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_input::mesh::{Mesh, Vertex};

    use super::*;

    /// A canvas of `side` pixels a side, filled with one straight colour.
    fn filled(side: u32, colour: [u8; 4]) -> Canvas {
        #[expect(clippy::cast_precision_loss, reason = "a few pixels")]
        let far = side as f32;
        let corner = |x: f32, y: f32| Vertex { pos: [x, y], colour };
        let mut mesh = Mesh::default();
        mesh.vertices.extend([
            corner(0.0, 0.0),
            corner(far, 0.0),
            corner(far, far),
            corner(0.0, far),
        ]);
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        let mut canvas = Canvas::new(side, side);
        canvas.draw(&mesh, [0.0, 0.0]);
        canvas
    }

    /// The luma at a pixel and the chroma pair of its block.
    fn at(picture: &Nv12, x: usize, y: usize) -> (u8, [u8; 2]) {
        let chroma = (y / 2) * picture.width() + (x / 2) * 2;
        (
            picture.luma()[y * picture.width() + x],
            [picture.chroma()[chroma], picture.chroma()[chroma + 1]],
        )
    }

    /// BT.709 in the limited range, as the recorder's conversion computes it before it rounds:
    /// luma, Cb and Cr of a straight RGB pixel.
    fn bt709(rgb: [f64; 3]) -> [f64; 3] {
        let [red, green, blue] = rgb;
        let luma = f64::from(KR) * red + f64::from(KG) * green + f64::from(KB) * blue;
        let chroma =
            |difference: f64, divisor: f32| 128.0 + 224.0 / 255.0 * difference / f64::from(divisor);
        [
            16.0 + 219.0 / 255.0 * luma,
            chroma(blue - luma, CB_DIVISOR),
            chroma(red - luma, CR_DIVISOR),
        ]
    }

    /// A value as a decoder's code: rounded to the nearest.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and clamped to 0..=255 before the cast"
    )]
    fn code(value: f64) -> u8 {
        value.round().clamp(0.0, 255.0) as u8
    }

    #[test]
    fn a_full_chroma_frame_fills_as_the_recorders_own_420_within_one_code() {
        const WIDTH: usize = 16;
        const HEIGHT: usize = 8;
        // Noise, so every 2 x 2 block mixes four different colours.
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut noise = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            f64::from(u8::try_from(state >> 56).unwrap())
        };
        let rgb: Vec<[f64; 3]> = (0..WIDTH * HEIGHT).map(|_| [noise(), noise(), noise()]).collect();
        // The 4:4:4 frame a decoder gives for it: each sample rounded on its own.
        let mut data = Vec::with_capacity(3 * WIDTH * HEIGHT);
        for channel in 0..3 {
            data.extend(rgb.iter().map(|pixel| code(bt709(*pixel)[channel])));
        }
        let frame = Frame::full_chroma(WIDTH, HEIGHT, 8, 0, data.clone()).unwrap();
        let mut picture = Nv12::new(WIDTH, HEIGHT, false);
        picture.fill(&frame).unwrap();

        assert_eq!(picture.luma(), &data[..WIDTH * HEIGHT], "the luma as it is");
        // The recorder's 4:2:0: each chroma sample of the block's mean colour.
        for (block, pair) in picture.chroma().as_chunks::<2>().0.iter().enumerate() {
            let (x, y) = (block % (WIDTH / 2) * 2, block / (WIDTH / 2) * 2);
            let pixels = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
            let mean = pixels.iter().fold([0.0; 3], |sum, (x, y)| {
                let pixel = rgb[y * WIDTH + x];
                [sum[0] + pixel[0] / 4.0, sum[1] + pixel[1] / 4.0, sum[2] + pixel[2] / 4.0]
            });
            let [_, cb, cr] = bt709(mean);
            for (ours, wanted) in pair.iter().zip([cb, cr]) {
                let off = (f64::from(*ours) - wanted).abs();
                assert!(off <= 1.0, "block ({x}, {y}): {ours} for {wanted:.2}, off by {off:.2}");
            }
        }
        // A 4:2:0 frame keeps its chroma as it is.
        let small: Vec<u8> =
            (0..WIDTH * HEIGHT * 3 / 2).map(|at| u8::try_from(at % 251).unwrap()).collect();
        let frame = Frame::yuv420(WIDTH, HEIGHT, 8, 0, small.clone()).unwrap();
        picture.fill(&frame).unwrap();
        let (u, v) = small[WIDTH * HEIGHT..].split_at(WIDTH * HEIGHT / 4);
        let pairs: Vec<u8> = u.iter().zip(v).flat_map(|(u, v)| [*u, *v]).collect();
        assert_eq!(picture.chroma(), pairs.as_slice());
    }

    #[test]
    fn opaque_colours_land_on_their_bt709_code_values() {
        let mut picture = Nv12::new(8, 8, false);
        picture.blend(&filled(4, [255, 255, 255, 255]), [2, 2]);
        assert_eq!(at(&picture, 2, 2), (235, [128, 128]), "white");
        assert_eq!(at(&picture, 5, 5), (235, [128, 128]), "white, the last pixel");
        assert_eq!(at(&picture, 1, 1), (16, [128, 128]), "left of the canvas");
        assert_eq!(at(&picture, 6, 6), (16, [128, 128]), "past the canvas");
        picture.blend(&filled(2, [255, 0, 0, 255]), [4, 4]);
        assert_eq!(at(&picture, 4, 4), (63, [102, 240]), "red");
        picture.blend(&filled(2, [0, 0, 255, 255]), [0, 6]);
        assert_eq!(at(&picture, 1, 7), (32, [240, 118]), "blue");
        let mut full = Nv12::new(4, 4, true);
        full.blend(&filled(2, [255, 255, 255, 255]), [0, 0]);
        assert_eq!(at(&full, 0, 0), (255, [128, 128]), "white in the full range");
        assert_eq!(at(&full, 3, 3), (0, [128, 128]), "black in the full range");
    }

    #[test]
    fn a_translucent_part_mixes_with_the_frame_and_a_clear_one_changes_nothing() {
        let mut picture = Nv12::new(4, 4, false);
        picture.blend(&filled(4, [255, 255, 255, 255]), [0, 0]);
        // Half black over white: half way between the two code values.
        picture.blend(&filled(2, [0, 0, 0, 128]), [0, 0]);
        let (luma, chroma) = at(&picture, 0, 0);
        assert!((124..=126).contains(&luma), "half black over white: {luma}");
        assert_eq!(chroma, [128, 128]);
        let before = picture.data.clone();
        picture.blend(&Canvas::new(4, 4), [0, 0]);
        assert_eq!(picture.data, before, "a clear canvas");
        // A canvas that reaches past the picture is cut at its edge.
        picture.blend(&filled(4, [255, 0, 0, 255]), [2, 2]);
        assert_eq!(at(&picture, 3, 3), (63, [102, 240]));
        assert_eq!(at(&picture, 1, 1).0, luma, "outside the cut canvas");
    }
}
