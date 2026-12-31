//! One axis of the composer's filter: which source pixels each new pixel takes, and how much of
//! each.
//!
//! - **A smaller picture.** Each new pixel is the mean of the area of the old picture it covers: a
//!   source pixel counts by the share of it inside that area. That is the filter that neither
//!   sharpens nor rings, and for a whole ratio (1440 to 720) the plain mean of each block.
//! - **A larger picture** (a small clip or cover in a larger video) takes the two pixels around each
//!   new pixel's centre by their distance: the area filter would show the old pixels as squares.
//! - **Exact weights.** A pixel's weights are whole numbers that sum to 256, so a flat area stays flat
//!   to the code value and the picture keeps its brightness.

/// The sum of one pixel's weights along an axis.
const UNIT: u32 = 256;

/// One axis (module doc).
#[derive(Debug)]
pub(crate) struct Axis {
    /// The source pixels one new pixel takes.
    taps: usize,
    /// Per new pixel: the first source pixel of its taps.
    first: Vec<u32>,
    /// Per new pixel: `taps` weights, summing to [`UNIT`].
    weights: Vec<u16>,
}

impl Axis {
    /// The axis that makes `to` pixels of `from`.
    pub(crate) fn new(from: usize, to: usize) -> Self {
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

    /// The first source pixel and the weights of new pixel `index`; the shader reads [`Self::words`].
    #[cfg(test)]
    pub(super) fn taps_of(&self, index: usize) -> (usize, &[u16]) {
        let first = self.first.get(index).map_or(0, |first| *first as usize);
        let weights = self.weights.get(index * self.taps..(index + 1) * self.taps);
        (first, weights.unwrap_or(&[]))
    }

    pub(crate) fn taps(&self) -> usize {
        self.taps
    }

    /// The axis as the shader reads it: per new pixel its first source pixel, then its weights, a
    /// 32-bit word each.
    pub(crate) fn words(&self, words: &mut Vec<u8>) {
        for (first, weights) in self.first.iter().zip(self.weights.chunks(self.taps.max(1))) {
            words.extend_from_slice(&first.to_le_bytes());
            words.extend(weights.iter().flat_map(|weight| u32::from(*weight).to_le_bytes()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
