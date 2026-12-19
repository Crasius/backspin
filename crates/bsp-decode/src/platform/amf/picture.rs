//! A decoded AMF picture in host memory as the seam's [`HostPicture`]: NV12 or P010 (the
//! decoder's outputs for 8 and 10 bits, luma then interleaved chroma, rows `pitch` bytes apart,
//! the picture at the plane's offset) into three planes without padding, chroma de-interleaved,
//! 10-bit samples moved from P010's high bits to the low ones. Only the stream's own size is
//! copied: the surface may be larger (the decoder's alignment).

use super::objects::PlaneView;
use crate::host::HostPicture;

/// What a read-back picture must be: the stream's shown size and depth, and its pts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub width: usize,
    pub height: usize,
    pub bit_depth: u8,
}

/// The picture of `planes` (luma, interleaved chroma) at `shape`, or `None` when the planes do
/// not hold it (module doc).
pub(super) fn host_picture(
    planes: &[PlaneView<'_>],
    shape: Shape,
    pts: i64,
) -> Option<HostPicture> {
    let [luma, chroma] = planes else { return None };
    let bytes = if shape.bit_depth > 8 { 2 } else { 1 };
    let (chroma_width, chroma_height) = (shape.width.div_ceil(2), shape.height.div_ceil(2));
    if !holds(luma, shape.width, shape.height, bytes)
        || !holds(chroma, chroma_width, chroma_height, 2 * bytes)
    {
        return None;
    }
    let luma_size = shape.width * shape.height * bytes;
    let chroma_size = chroma_width * chroma_height * bytes;
    let mut data = vec![0; luma_size + 2 * chroma_size];
    let (y, uv) = data.split_at_mut(luma_size);
    let (u, v) = uv.split_at_mut(chroma_size);
    let luma_rows = rows(luma, shape.width * bytes, shape.height);
    for (row, out) in luma_rows.zip(y.chunks_exact_mut(shape.width * bytes)) {
        copy_samples(row, out, bytes);
    }
    let chroma_rows = rows(chroma, chroma_width * 2 * bytes, chroma_height);
    let planes =
        u.chunks_exact_mut(chroma_width * bytes).zip(v.chunks_exact_mut(chroma_width * bytes));
    for (row, (u, v)) in chroma_rows.zip(planes) {
        split_chroma(row, u, v, bytes);
    }
    let picture = HostPicture {
        width: shape.width,
        height: shape.height,
        bit_depth: shape.bit_depth,
        full_chroma: false,
        pts,
        data,
    };
    picture.is_whole().then_some(picture)
}

/// Whether `plane` has `width` x `height` samples of `sample` bytes from its offset on.
fn holds(plane: &PlaneView<'_>, width: usize, height: usize, sample: usize) -> bool {
    plane.sample == sample && plane.size.0 >= width && plane.size.1 >= height
}

/// The first `length` bytes of each of `height` rows from the plane's offset.
fn rows<'a>(
    plane: &'a PlaneView<'_>,
    length: usize,
    height: usize,
) -> impl Iterator<Item = &'a [u8]> {
    let start = plane.offset.1 * plane.pitch + plane.offset.0 * plane.sample;
    plane.bytes[start..].chunks(plane.pitch).take(height).map(move |row| &row[..length])
}

/// Copies samples of `bytes` bytes: 8-bit as they are, P010's (value in the high 10 bits) as
/// little-endian values in the low bits.
fn copy_samples(from: &[u8], to: &mut [u8], bytes: usize) {
    if bytes == 1 {
        to.copy_from_slice(from);
        return;
    }
    for (from, to) in from.as_chunks::<2>().0.iter().zip(to.as_chunks_mut::<2>().0) {
        *to = high_to_low(*from);
    }
}

/// Splits a row of interleaved chroma pairs into its U and V rows, as [`copy_samples`] copies.
fn split_chroma(from: &[u8], u: &mut [u8], v: &mut [u8], bytes: usize) {
    if bytes == 1 {
        for ((&[first, second], u), v) in from.as_chunks::<2>().0.iter().zip(u).zip(v) {
            *u = first;
            *v = second;
        }
        return;
    }
    let (u, v) = (u.as_chunks_mut::<2>().0, v.as_chunks_mut::<2>().0);
    for ((&[u0, u1, v0, v1], u), v) in from.as_chunks::<4>().0.iter().zip(u).zip(v) {
        *u = high_to_low([u0, u1]);
        *v = high_to_low([v0, v1]);
    }
}

/// A P010 sample (little-endian, value in the high 10 bits) with its value in the low bits.
const fn high_to_low(sample: [u8; 2]) -> [u8; 2] {
    (u16::from_le_bytes(sample) >> 6).to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(
        bytes: &[u8],
        pitch: usize,
        offset: (usize, usize),
        size: (usize, usize),
        sample: usize,
    ) -> PlaneView<'_> {
        PlaneView { bytes, pitch, offset, size, sample }
    }

    #[test]
    fn nv12_from_a_padded_offset_surface_becomes_three_planes_of_the_streams_size() {
        // A 4 x 4 surface (pitch 6) holding a 3 x 3 picture from column 1, row 1.
        #[rustfmt::skip]
        let y = [
            0, 0, 0, 0, 0, 0,
            0, 1, 2, 3, 0, 0,
            0, 4, 5, 6, 0, 0,
            0, 7, 8, 9, 0, 0,
        ];
        // 2 x 2 chroma pairs (pitch 6), no offset.
        #[rustfmt::skip]
        let uv = [
            10, 20, 11, 21, 0, 0,
            12, 22, 13, 23, 0, 0,
        ];
        let planes = [plane(&y, 6, (1, 1), (3, 3), 1), plane(&uv, 6, (0, 0), (2, 2), 2)];
        let shape = Shape { width: 3, height: 3, bit_depth: 8 };
        let picture = host_picture(&planes, shape, 7).unwrap();
        let expected: Vec<u8> = (1..=9).chain([10, 11, 12, 13]).chain([20, 21, 22, 23]).collect();
        assert_eq!((picture.pts, picture.full_chroma, picture.data), (7, false, expected));
    }

    #[test]
    fn p010_samples_move_to_the_low_bits_and_a_small_plane_is_refused() {
        let sample = |value: u16| (value << 6).to_le_bytes();
        let y: Vec<u8> = [1, 2, 3, 1023].into_iter().flat_map(sample).collect();
        let uv: Vec<u8> = [512, 64].into_iter().flat_map(sample).collect();
        let planes = [plane(&y, 4, (0, 0), (2, 2), 2), plane(&uv, 4, (0, 0), (1, 1), 4)];
        let shape = Shape { width: 2, height: 2, bit_depth: 10 };
        let picture = host_picture(&planes, shape, 0).unwrap();
        let expected: Vec<u8> =
            [1_u16, 2, 3, 1023, 512, 64].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(picture.data, expected);
        // An 8-bit picture asked of 16-bit planes, or a picture larger than its plane: no picture.
        assert!(host_picture(&planes, Shape { bit_depth: 8, ..shape }, 0).is_none());
        assert!(host_picture(&planes, Shape { width: 3, ..shape }, 0).is_none());
    }
}
