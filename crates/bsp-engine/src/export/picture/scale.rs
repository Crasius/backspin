//! A picture of another size for an export: an area filter over the NV12 planes, on the CPU.
//!
//! - **Where.** After the blend and before the upload, on the thread that encodes. The frames
//!   are in memory already (read back from the decoder, `super`'s module doc), so no GPU pass is
//!   needed, and the smaller picture makes the upload smaller. The layers are painted on the
//!   clip's own picture first, so it is scaled with it and stands where the editor shows it.
//! - **The filter.** Each pixel of the new picture is the mean of the area of the old one it
//!   covers: a source pixel counts by the share of it inside that area. That is the filter
//!   that neither sharpens nor rings, and for a whole ratio (1440 to 720) the plain mean of
//!   each block. The two axes are done one after the other: down first, into one line of
//!   sixteen-bit sums the width of the old picture, then across into the new row. The pass
//!   down is a weighted sum of whole rows, which the compiler turns into vector code for every
//!   x86-64 CPU; the pass across runs over the new picture's rows only.
//! - **A larger picture** (a small clip or cover in a larger video, `super::compose`) takes the
//!   two pixels around each new pixel's centre by their distance: the area filter would show the
//!   old pixels as squares.
//! - **Exact weights.** A pixel's weights are whole numbers that sum to 256 in each axis, so a
//!   flat area stays flat to the code value and the picture keeps its brightness.
//! - **Chroma.** The interleaved plane is scaled the same way, U and V each by themselves, to
//!   half the new picture's size. The stream's range and matrix stay as they are.

use super::blend::Nv12;
use crate::export::ExportError;

/// The sum of one pixel's weights along an axis.
const UNIT: u32 = 256;

/// One axis of the filter: which source pixels each new pixel takes, and how much of each.
#[derive(Debug)]
struct Axis {
    /// The source pixels one new pixel takes.
    taps: usize,
    /// Per new pixel: the first source pixel of its taps.
    first: Vec<u32>,
    /// Per new pixel: `taps` weights, summing to [`UNIT`].
    weights: Vec<u16>,
}

impl Axis {
    /// The axis that makes `to` pixels of `from`.
    fn new(from: usize, to: usize) -> Self {
        let (from, to) = (from.max(1) as u64, to.max(1) as u64);
        if to > from {
            return Self::between(from, to);
        }
        // In units of a `to`-th of a source pixel, new pixel `i` covers `[i * from, (i + 1) *
        // from)` and source pixel `j` covers `[j * to, (j + 1) * to)`.
        let low = |i: u64| i * from / to;
        let high = |i: u64| ((i + 1) * from).div_ceil(to);
        let taps = (0..to).map(|i| high(i) - low(i)).max().unwrap_or(1).min(from);
        let mut first = Vec::with_capacity(usize::try_from(to).unwrap_or(0));
        let mut weights = Vec::with_capacity(usize::try_from(to * taps).unwrap_or(0));
        for i in 0..to {
            let start = low(i).min(from - taps);
            let (area_low, area_high) = (i * from, (i + 1) * from);
            let begin = weights.len();
            let mut sum = 0u32;
            for j in start..start + taps {
                let overlap = ((j + 1) * to).min(area_high).saturating_sub((j * to).max(area_low));
                let weight = u32::try_from((overlap * u64::from(UNIT) + from / 2) / from)
                    .unwrap_or(UNIT)
                    .min(UNIT);
                sum += weight;
                weights.push(u16::try_from(weight).unwrap_or(0));
            }
            // The rounding's rest goes to the pixel that counts most.
            if let Some(largest) = weights.get_mut(begin..).and_then(|w| w.iter_mut().max()) {
                let fixed = (u32::from(*largest) + UNIT).saturating_sub(sum);
                *largest = u16::try_from(fixed).unwrap_or(0);
            }
            first.push(u32::try_from(start).unwrap_or(0));
        }
        Self { taps: usize::try_from(taps).unwrap_or(1), first, weights }
    }

    /// The axis that makes more pixels, `to` of `from`: each from the two around its centre.
    fn between(from: u64, to: u64) -> Self {
        let unit = u64::from(UNIT);
        let taps = from.min(2);
        let (mut first, mut weights) = (Vec::new(), Vec::new());
        for i in 0..to {
            // The centre of new pixel `i`, from the centre of source pixel 0, in units of a
            // `2 * to`-th of a source pixel; outside the outer centres the edge stands.
            let centre = ((2 * i + 1) * from).saturating_sub(to).min((from - 1) * 2 * to);
            let start = (centre / (2 * to)).min(from - taps);
            let second = ((centre - start * 2 * to) * unit + to) / (2 * to);
            let second = u16::try_from(second.min(unit)).unwrap_or(0);
            first.push(u32::try_from(start).unwrap_or(0));
            weights.push(256 - second);
            if taps == 2 {
                weights.push(second);
            }
        }
        Self { taps: usize::try_from(taps).unwrap_or(1), first, weights }
    }

    /// The first source pixel and the weights of new pixel `index`.
    fn taps_of(&self, index: usize) -> (usize, &[u16]) {
        let first = self.first.get(index).map_or(0, |first| *first as usize);
        let weights = self.weights.get(index * self.taps..(index + 1) * self.taps);
        (first, weights.unwrap_or(&[]))
    }
}

/// The two axes of one plane.
#[derive(Debug)]
struct PlaneScale {
    down: Axis,
    across: Axis,
}

/// Scales pictures of one size to another (module doc).
#[derive(Debug)]
pub(crate) struct Scaler {
    from: [usize; 2],
    to: [usize; 2],
    luma: PlaneScale,
    chroma: PlaneScale,
    /// One row after the pass down: the source's width, each value [`UNIT`] times a code value.
    line: Vec<u16>,
}

impl Scaler {
    /// A scaler from pictures of `from` to pictures of `to` pixels (width, height), all even.
    pub(crate) fn new(from: [usize; 2], to: [usize; 2]) -> Self {
        let plane = |from: [usize; 2], to: [usize; 2]| PlaneScale {
            across: Axis::new(from[0], to[0]),
            down: Axis::new(from[1], to[1]),
        };
        let half = |size: [usize; 2]| size.map(|side| side / 2);
        Self {
            from,
            to,
            luma: plane(from, to),
            chroma: plane(half(from), half(to)),
            line: vec![0; from[0]],
        }
    }

    /// Fills `out` with `picture` at the new size.
    pub(crate) fn scale(&mut self, picture: &Nv12, out: &mut Nv12) -> Result<(), ExportError> {
        let fits = [picture.width(), picture.height()] == self.from
            && [out.width(), out.height()] == self.to;
        if !fits {
            return Err(ExportError::Picture("its size"));
        }
        let (from_width, to_width) = (self.from[0], self.to[0]);
        let (luma, chroma) = out.planes_mut();
        plane::<1>(&self.luma, (picture.luma(), from_width), (luma, to_width), &mut self.line);
        plane::<2>(
            &self.chroma,
            (picture.chroma(), from_width),
            (chroma, to_width),
            &mut self.line,
        );
        Ok(())
    }
}

/// Scales one plane of samples of `N` bytes (1 for luma, 2 for the interleaved chroma pair):
/// `from` and `to` are its bytes and the bytes of one row.
fn plane<const N: usize>(
    scale: &PlaneScale,
    (from, from_row): (&[u8], usize),
    (to, to_row): (&mut [u8], usize),
    line: &mut [u16],
) {
    for (y, out) in to.chunks_exact_mut(to_row.max(1)).enumerate() {
        let (first, weights) = scale.down.taps_of(y);
        line.fill(0);
        let rows = from.chunks_exact(from_row.max(1)).skip(first);
        for (row, weight) in rows.zip(weights) {
            if *weight == 0 {
                continue;
            }
            // At most 255 * 256 in all: the weights sum to `UNIT`.
            for (sum, value) in line.iter_mut().zip(row) {
                *sum += weight * u16::from(*value);
            }
        }
        // Two and three taps are the steps from 1440p and 2160p to 1080p, 720p and 480p: with
        // the count known the loop over them unrolls, less than half the time of the open one.
        match scale.across.taps {
            2 => across::<N, 2>(&scale.across, line, out),
            3 => across::<N, 3>(&scale.across, line, out),
            _ => across_any::<N>(&scale.across, line, out),
        }
    }
}

/// The pass across for an axis of `T` taps: every sample of `out` from its taps of `line`.
fn across<const N: usize, const T: usize>(axis: &Axis, line: &[u16], out: &mut [u8]) {
    let samples = out.as_chunks_mut::<N>().0.iter_mut();
    for ((sample, first), weights) in samples.zip(&axis.first).zip(axis.weights.as_chunks::<T>().0)
    {
        let start = *first as usize * N;
        if let Some(taken) = line.get(start..start + T * N) {
            *sample = weighted::<N>(taken, weights);
        }
    }
}

/// [`across`] for any number of taps.
fn across_any<const N: usize>(axis: &Axis, line: &[u16], out: &mut [u8]) {
    let samples = out.as_chunks_mut::<N>().0.iter_mut();
    let taps = axis.weights.chunks_exact(axis.taps.max(1));
    for ((sample, first), weights) in samples.zip(&axis.first).zip(taps) {
        let start = *first as usize * N;
        if let Some(taken) = line.get(start..start + axis.taps * N) {
            *sample = weighted::<N>(taken, weights);
        }
    }
}

/// One new sample: the sums of `taken`, one per tap, each by its weight, as code values.
#[inline]
fn weighted<const N: usize>(taken: &[u16], weights: &[u16]) -> [u8; N] {
    let mut sums = [0u32; N];
    for (values, weight) in taken.as_chunks::<N>().0.iter().zip(weights) {
        for (sum, value) in sums.iter_mut().zip(values) {
            *sum += u32::from(*value) * u32::from(*weight);
        }
    }
    // `UNIT * UNIT` times the code value, rounded.
    sums.map(|sum| u8::try_from((sum + (UNIT * UNIT) / 2) >> 16).unwrap_or(u8::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture with `luma(x, y)` in its luma plane and `chroma(x, y)` as the U and V of each
    /// block.
    fn picture(
        [width, height]: [usize; 2],
        luma: impl Fn(usize, usize) -> u8,
        chroma: impl Fn(usize, usize) -> [u8; 2],
    ) -> Nv12 {
        let mut picture = Nv12::new(width, height, false);
        let (y, uv) = picture.planes_mut();
        for (at, value) in y.iter_mut().enumerate() {
            *value = luma(at % width, at / width);
        }
        for (at, pair) in uv.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            *pair = chroma(at % (width / 2), at / (width / 2));
        }
        picture
    }

    fn scaled(source: &Nv12, to: [usize; 2]) -> Nv12 {
        let mut out = Nv12::new(to[0], to[1], false);
        Scaler::new([source.width(), source.height()], to).scale(source, &mut out).unwrap();
        out
    }

    #[test]
    fn a_whole_ratio_is_the_mean_of_each_block() {
        // Luma blocks of 10, 20, 30, 40: the mean is 25. Chroma blocks likewise, U and V apart.
        let luma = |x: usize, y: usize| [[10, 20], [30, 40]][y % 2][x % 2];
        let chroma = |x: usize, y: usize| {
            let step = u8::try_from((y % 2) * 2 + x % 2).unwrap();
            [100 + step * 4, 200 - step * 8]
        };
        let half = scaled(&picture([8, 8], luma, chroma), [4, 4]);
        assert!(half.luma().iter().all(|value| *value == 25), "{:?}", half.luma());
        assert_eq!(half.chroma(), [106, 188].repeat(4), "U and V each their own mean");
        // The same size is a copy.
        let source = picture(
            [8, 4],
            |x, y| u8::try_from(x * 9 + y * 31).unwrap(),
            |x, _| [u8::try_from(x * 20).unwrap(), 7],
        );
        let same = scaled(&source, [8, 4]);
        assert_eq!((same.luma(), same.chroma()), (source.luma(), source.chroma()));
    }

    #[test]
    fn a_larger_picture_runs_from_pixel_to_pixel_without_steps() {
        let source = picture([4, 2], |x, _| [0, 80, 160, 240][x], |x, _| [[90, 200], [130, 40]][x]);
        let out = scaled(&source, [8, 4]);
        assert_eq!(out.luma()[..8], [0, 20, 60, 100, 140, 180, 220, 240]);
        assert_eq!(out.chroma()[..8], [90, 200, 100, 160, 120, 80, 130, 40]);
        let flat = scaled(&picture([640, 360], |_, _| 77, |_, _| [90, 201]), [2560, 1440]);
        assert!(flat.luma().iter().all(|value| *value == 77));
        assert!(flat.chroma().as_chunks::<2>().0.iter().all(|pair| *pair == [90, 201]));
    }

    #[test]
    fn a_pixel_counts_by_the_share_of_it_inside_the_new_pixel() {
        // Three pixels into two: each new pixel is one whole pixel and half of the middle one.
        let source = picture([6, 2], |x, _| [0, 90, 240][x % 3], |_, _| [128, 128]);
        let out = scaled(&source, [4, 2]);
        assert_eq!(out.luma()[..4], [30, 190, 30, 190], "(0 + 45) / 1.5 and (45 + 240) / 1.5");
        // 1440 lines to 1080 and to 480: a flat picture stays flat to the code value, in both
        // planes, and a ramp keeps its mean.
        for to in [[1920, 1080], [854, 480], [1280, 720]] {
            let flat = scaled(&picture([2560, 1440], |_, _| 77, |_, _| [90, 201]), to);
            assert!(flat.luma().iter().all(|value| *value == 77), "{to:?}");
            assert_eq!(flat.chroma()[..4], [90, 201, 90, 201], "{to:?}");
            assert!(flat.chroma().as_chunks::<2>().0.iter().all(|pair| *pair == [90, 201]));
        }
        // 2160 lines to 480: more taps than the unrolled passes take.
        let small = scaled(&picture([3840, 2160], |_, _| 201, |_, _| [16, 240]), [854, 480]);
        assert!(small.luma().iter().all(|value| *value == 201));
        assert!(small.chroma().as_chunks::<2>().0.iter().all(|pair| *pair == [16, 240]));
        let ramp = |x: usize, y: usize| u8::try_from((x * 200 / 2560) + (y * 50 / 1440)).unwrap();
        let source = picture([2560, 1440], ramp, |_, _| [128, 128]);
        let out = scaled(&source, [1920, 1080]);
        let mean = |plane: &[u8]| {
            let sum: u64 = plane.iter().map(|value| u64::from(*value)).sum();
            #[expect(clippy::cast_precision_loss, reason = "a sum over one picture")]
            let mean = sum as f64 / plane.len() as f64;
            mean
        };
        let drift = (mean(out.luma()) - mean(source.luma())).abs();
        assert!(drift < 0.1, "the brightness stays: {drift}");
        // The ramp's ends are where they were: the left edge dark, the right edge bright.
        assert!(
            out.luma()[0] <= 1 && out.luma()[1919] >= 198,
            "{} {}",
            out.luma()[0],
            out.luma()[1919]
        );
    }

    #[test]
    fn every_pixels_weights_sum_to_the_unit_and_stay_inside_the_picture() {
        for (from, to) in
            [(2560, 1920), (1440, 1080), (1440, 480), (2560, 854), (720, 720), (6, 4), (2, 4)]
        {
            let axis = Axis::new(from, to);
            for index in 0..to {
                let (first, weights) = axis.taps_of(index);
                let sum: u32 = weights.iter().map(|weight| u32::from(*weight)).sum();
                assert_eq!(sum, UNIT, "{from} to {to}, pixel {index}");
                assert!(first + weights.len() <= from, "{from} to {to}, pixel {index}");
            }
        }
        let mut out = Nv12::new(4, 4, false);
        let wrong = Scaler::new([8, 8], [4, 4]).scale(&Nv12::new(8, 6, false), &mut out);
        assert!(matches!(wrong, Err(ExportError::Picture(_))), "a picture of another size");
    }
}
