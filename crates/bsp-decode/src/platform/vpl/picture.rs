//! A mapped output surface into a [`HostPicture`] (module doc of `super`, Frames): the planes the
//! runtime lays out in system memory, row by row at the surface's pitch, into the planar layout
//! the seam hands out.
//!
//! | Format | Planes read | Samples |
//! |---|---|---|
//! | NV12 | `Y`, then `UV` interleaved at half size | 8 bits |
//! | P010 | the same in 16-bit words | 10 bits in the high bits when `Shift` is set, else the low |
//! | AYUV | one plane from `V`: bytes V, U, Y, A per pixel | 8 bits |
//! | Y410 | one plane from `Y410` (the `UV` pointer): a 32-bit word per pixel, U in bits 0..10, Y in 10..20, V in 20..30 | 10 bits |
//!
//! Each plane is read through a slice of exactly the bytes the layout names, so a pitch or a
//! size that does not fit fails before a byte is copied.

use bsp_sdk::vpl::vpl_sys::{MFX_FOURCC_AYUV, MFX_FOURCC_NV12, MFX_FOURCC_P010, MFX_FOURCC_Y410};

use crate::host::HostPicture;

/// One of the surface's plane pointers (`mfxFrameData`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pointer {
    Y,
    Uv,
    V,
}

/// How a mapped surface lies (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub fourcc: u32,
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next.
    pub pitch: usize,
    /// P010's samples are in the high bits.
    pub shift: bool,
}

impl Layout {
    /// The planes the format reads: each pointer with the bytes from it the picture needs, or
    /// `None` for a format this module does not read or a pitch below a row.
    pub(super) fn planes(&self) -> Option<Vec<(Pointer, usize)>> {
        let (half_width, half_height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let span = |rows: usize, row: usize| {
            (row <= self.pitch && rows > 0).then(|| self.pitch * (rows - 1) + row)
        };
        let planes = match self.fourcc {
            MFX_FOURCC_NV12 => vec![
                (Pointer::Y, span(self.height, self.width)?),
                (Pointer::Uv, span(half_height, 2 * half_width)?),
            ],
            MFX_FOURCC_P010 => vec![
                (Pointer::Y, span(self.height, 2 * self.width)?),
                (Pointer::Uv, span(half_height, 4 * half_width)?),
            ],
            MFX_FOURCC_AYUV => vec![(Pointer::V, span(self.height, 4 * self.width)?)],
            MFX_FOURCC_Y410 => vec![(Pointer::Uv, span(self.height, 4 * self.width)?)],
            _ => return None,
        };
        Some(planes)
    }

    /// The picture of `pts` from `planes`, one slice per entry of [`Layout::planes`] in its
    /// order; `None` when a slice is shorter than the layout says.
    pub(super) fn copy(&self, planes: &[&[u8]], pts: i64) -> Option<HostPicture> {
        let needed = self.planes()?;
        let fits = needed.len() == planes.len()
            && needed.iter().zip(planes).all(|((_, length), plane)| plane.len() >= *length);
        if !fits || self.width == 0 || self.height == 0 {
            return None;
        }
        let (bit_depth, full_chroma, data) = match (self.fourcc, planes) {
            (MFX_FOURCC_NV12, [y, uv]) => (8, false, self.nv12(y, uv)),
            (MFX_FOURCC_P010, [y, uv]) => (10, false, self.p010(y, uv)),
            (MFX_FOURCC_AYUV, [packed]) => (8, true, self.ayuv(packed)),
            (MFX_FOURCC_Y410, [packed]) => (10, true, self.y410(packed)),
            _ => return None,
        };
        let (width, height) = (self.width, self.height);
        Some(HostPicture { width, height, bit_depth, full_chroma, pts, data })
    }

    /// The rows of a plane: `rows` slices of `row` bytes at the pitch.
    fn rows<'a>(&self, plane: &'a [u8], rows: usize, row: usize) -> impl Iterator<Item = &'a [u8]> {
        plane.chunks(self.pitch).take(rows).map(move |line| line.get(..row).unwrap_or_default())
    }

    fn nv12(&self, y: &[u8], uv: &[u8]) -> Vec<u8> {
        let (half_width, half_height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let mut data = Vec::with_capacity(self.width * self.height + 2 * half_width * half_height);
        self.rows(y, self.height, self.width).for_each(|row| data.extend_from_slice(row));
        for offset in [0, 1] {
            for row in self.rows(uv, half_height, 2 * half_width) {
                data.extend(row.iter().skip(offset).step_by(2));
            }
        }
        data
    }

    fn p010(&self, y: &[u8], uv: &[u8]) -> Vec<u8> {
        let (half_width, half_height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let samples = self.width * self.height + 2 * half_width * half_height;
        let mut data = Vec::with_capacity(2 * samples);
        let shift = if self.shift { 6 } else { 0 };
        let mut push = |pair: &[u8; 2]| {
            let word = u16::from_le_bytes(*pair) >> shift;
            data.extend_from_slice(&(word & 0x3ff).to_le_bytes());
        };
        for row in self.rows(y, self.height, 2 * self.width) {
            row.as_chunks::<2>().0.iter().for_each(&mut push);
        }
        for offset in [0, 1] {
            for row in self.rows(uv, half_height, 4 * half_width) {
                row.as_chunks::<2>().0.iter().skip(offset).step_by(2).for_each(&mut push);
            }
        }
        data
    }

    fn ayuv(&self, packed: &[u8]) -> Vec<u8> {
        let mut data = Vec::with_capacity(3 * self.width * self.height);
        // Bytes V, U, Y, A per pixel: Y first, then U, then V.
        for byte in [2, 1, 0] {
            for row in self.rows(packed, self.height, 4 * self.width) {
                data.extend(
                    row.as_chunks::<4>().0.iter().filter_map(|pixel| pixel.get(byte).copied()),
                );
            }
        }
        data
    }

    fn y410(&self, packed: &[u8]) -> Vec<u8> {
        let mut data = Vec::with_capacity(6 * self.width * self.height);
        // U in bits 0..10, Y in 10..20, V in 20..30: Y first, then U, then V.
        for shift in [10, 0, 20] {
            for row in self.rows(packed, self.height, 4 * self.width) {
                for pixel in row.as_chunks::<4>().0 {
                    let word = u32::from_le_bytes(*pixel);
                    let sample = u16::try_from((word >> shift) & 0x3ff).unwrap_or(0);
                    data.extend_from_slice(&sample.to_le_bytes());
                }
            }
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(fourcc: u32, width: usize, height: usize, pitch: usize) -> Layout {
        Layout { fourcc, width, height, pitch, shift: false }
    }

    fn words(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    #[test]
    fn nv12_rows_at_the_pitch_become_planar_with_odd_sizes_rounded_up() {
        // 3 x 3 luma at pitch 4, 2 x 2 chroma pairs at pitch 4 (one byte of padding a row).
        let y = [1, 2, 3, 0xee, 4, 5, 6, 0xee, 7, 8, 9];
        let uv = [10, 20, 11, 21, 12, 22, 13, 23];
        let nv12 = layout(MFX_FOURCC_NV12, 3, 3, 4);
        assert_eq!(nv12.planes(), Some(vec![(Pointer::Y, 11), (Pointer::Uv, 8)]));
        let picture = nv12.copy(&[&y, &uv], 42).unwrap();
        assert_eq!(picture.data, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 20, 21, 22, 23]);
        assert_eq!((picture.bit_depth, picture.full_chroma, picture.pts), (8, false, 42));
        assert!(picture.is_whole());
        assert_eq!(nv12.copy(&[&y[..10], &uv], 0), None, "a plane shorter than the layout");
        assert_eq!(layout(MFX_FOURCC_NV12, 8, 2, 4).planes(), None, "a pitch below a row");
    }

    #[test]
    fn p010_keeps_ten_bits_in_the_low_bits_whether_or_not_the_runtime_shifted_them() {
        let (luma, cb, cr) = ([1_u16, 2, 3, 1023], 512_u16, 64_u16);
        for shift in [false, true] {
            let up = |value: u16| if shift { value << 6 } else { value };
            let y = words(&luma.map(up));
            let uv = words(&[up(cb), up(cr)]);
            let p010 = Layout { shift, ..layout(MFX_FOURCC_P010, 2, 2, 4) };
            let picture = p010.copy(&[&y, &uv], 1).unwrap();
            assert_eq!(picture.data, words(&[1, 2, 3, 1023, 512, 64]), "shift {shift}");
            assert_eq!(picture.bit_depth, 10);
            assert!(picture.is_whole());
        }
    }

    #[test]
    fn packed_four_four_four_unpacks_into_three_full_planes() {
        // Two pixels: V, U, Y, A each.
        let ayuv = [30, 20, 10, 255, 31, 21, 11, 255];
        let picture = layout(MFX_FOURCC_AYUV, 2, 1, 8).copy(&[&ayuv], 3).unwrap();
        assert_eq!(picture.data, [10, 11, 20, 21, 30, 31]);
        assert!(picture.full_chroma && picture.is_whole());
        let pixel = |u: u32, y: u32, v: u32| (u | (y << 10) | (v << 20) | (3 << 30)).to_le_bytes();
        let y410: Vec<u8> = [pixel(100, 900, 7), pixel(101, 901, 8)].concat();
        let picture = layout(MFX_FOURCC_Y410, 2, 1, 8).copy(&[&y410], 4).unwrap();
        assert_eq!(picture.data, words(&[900, 901, 100, 101, 7, 8]));
        assert!(picture.full_chroma && picture.is_whole() && picture.bit_depth == 10);
    }

    #[test]
    fn a_format_the_decoder_never_asks_for_is_not_read() {
        let yuy2 = u32::from_le_bytes(*b"YUY2");
        assert_eq!(layout(yuy2, 2, 2, 8).planes(), None);
        assert_eq!(layout(yuy2, 2, 2, 8).copy(&[], 0), None);
    }
}
