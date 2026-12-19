//! [`Frame`]: one decoded picture as planes of samples, in this crate's memory.
//!
//! No decoder of this crate makes one: every video frame is decoded on the graphics card,
//! and `bsp-decode` hands its planes over ([`Frame::yuv420`], [`Frame::full_chroma`])
//! for the still recipe (`crate::thumbnail`) and the export's picture.
//!
//! All read the same way: 4:2:0 or 4:4:4 by [`Frame::chroma`], one byte per sample at 8 bits and
//! a little-endian `u16` above.

use crate::codec::av1::Chroma;

/// One plane of a [`Frame`]: `height` rows of `width` samples, `stride` bytes apart; samples
/// above 8 bits are little-endian `u16`.
#[derive(Clone, Copy, Debug)]
pub struct PlaneRef<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plane {
    Y,
    U,
    V,
}

/// A decoded picture (module doc): the Y plane, then U, then V, each without padding.
pub struct Frame {
    data: Vec<u8>,
    width: usize,
    height: usize,
    bit_depth: u8,
    /// `Yuv420` or `Yuv444`.
    chroma: Chroma,
    pts: i64,
}

impl Frame {
    /// A 4:4:4 picture of `width` x `height` from `data`: the Y plane, then U, then V, each
    /// `height` rows of `width` samples without padding, samples above 8 bits as little-endian
    /// `u16` with the value in the low bits. `None` when `data` is not exactly that long.
    pub fn full_chroma(
        width: usize,
        height: usize,
        bit_depth: u8,
        pts: i64,
        data: Vec<u8>,
    ) -> Option<Self> {
        Self::planar(width, height, bit_depth, Chroma::Yuv444, pts, data)
    }

    /// A 4:2:0 picture of `width` x `height` from `data`: the Y plane of `height` rows of
    /// `width` samples, then U, then V, each `height.div_ceil(2)` rows of `width.div_ceil(2)`
    /// samples, without padding; samples above 8 bits as in [`Frame::full_chroma`]. `None` when
    /// `data` is not exactly that long.
    pub fn yuv420(
        width: usize,
        height: usize,
        bit_depth: u8,
        pts: i64,
        data: Vec<u8>,
    ) -> Option<Self> {
        Self::planar(width, height, bit_depth, Chroma::Yuv420, pts, data)
    }

    fn planar(
        width: usize,
        height: usize,
        bit_depth: u8,
        chroma: Chroma,
        pts: i64,
        data: Vec<u8>,
    ) -> Option<Self> {
        let frame = Self { data, width, height, bit_depth, chroma, pts };
        let (luma, chroma) = frame.lens();
        (width > 0 && height > 0 && frame.data.len() == luma + 2 * chroma).then_some(frame)
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn bit_depth(&self) -> u8 {
        self.bit_depth
    }

    pub fn chroma(&self) -> Chroma {
        self.chroma
    }

    /// The pts the sample was sent with.
    pub fn pts(&self) -> i64 {
        self.pts
    }

    /// A plane's samples.
    pub fn plane(&self, plane: Plane) -> Option<PlaneRef<'_>> {
        let (offset, width, height) = self.place(plane);
        let stride = width * self.bytes_per_sample();
        let data = self.data.get(offset..offset + stride * height)?;
        Some(PlaneRef { data, stride, width, height })
    }

    fn bytes_per_sample(&self) -> usize {
        if self.bit_depth > 8 { 2 } else { 1 }
    }

    fn chroma_size(&self) -> (usize, usize) {
        if self.chroma == Chroma::Yuv444 {
            (self.width, self.height)
        } else {
            (self.width.div_ceil(2), self.height.div_ceil(2))
        }
    }

    /// The bytes of the luma plane and of one chroma plane.
    fn lens(&self) -> (usize, usize) {
        let (chroma_width, chroma_height) = self.chroma_size();
        let bytes = self.bytes_per_sample();
        (self.width * self.height * bytes, chroma_width * chroma_height * bytes)
    }

    /// (offset, width, height) of a plane in `data`.
    fn place(&self, plane: Plane) -> (usize, usize, usize) {
        let (luma, chroma) = self.lens();
        let (chroma_width, chroma_height) = self.chroma_size();
        match plane {
            Plane::Y => (0, self.width, self.height),
            Plane::U => (luma, chroma_width, chroma_height),
            Plane::V => (luma + chroma, chroma_width, chroma_height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Frame, Plane};

    /// A 4:2:0 picture keeps its planes where the data put them, with the chroma planes at half
    /// the size rounded up; a buffer of any other length is refused.
    #[test]
    fn a_yuv420_picture_takes_planes_of_half_the_size_rounded_up() {
        let (width, height) = (5, 3);
        let (luma, chroma) = (width * height, 3 * 2);
        let data: Vec<u8> = (0..luma + 2 * chroma).map(|n| u8::try_from(n).unwrap()).collect();
        let frame = Frame::yuv420(width, height, 8, 7, data.clone()).unwrap();
        assert_eq!((frame.width(), frame.height(), frame.pts()), (5, 3, 7));
        let plane = |which| frame.plane(which).unwrap();
        assert_eq!((plane(Plane::Y).width, plane(Plane::Y).height), (5, 3));
        assert_eq!((plane(Plane::U).width, plane(Plane::U).height), (3, 2));
        assert_eq!(plane(Plane::U).data, &data[luma..luma + chroma]);
        assert_eq!(plane(Plane::V).data, &data[luma + chroma..]);
        assert!(Frame::yuv420(width, height, 8, 0, data[1..].to_vec()).is_none());
        assert!(Frame::yuv420(0, height, 8, 0, Vec::new()).is_none());
        // Ten bits: two bytes a sample.
        let wide = vec![0; 2 * (luma + 2 * chroma)];
        assert_eq!(
            Frame::yuv420(width, height, 10, 0, wide).unwrap().plane(Plane::V).unwrap().stride,
            6
        );
    }
}
