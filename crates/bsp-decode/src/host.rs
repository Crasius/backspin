//! Pictures in system memory: what AMF and oneVPL hand out, what an NVDEC frame downloads to,
//! and what the pattern backend draws ([`HostPicture`]); as bsp-media's [`Frame`] for the stills,
//! whose scaling and RGBA conversion bsp-media keeps, and for the player's renderer. The planes
//! move over as they are, 4:2:0 ([`Frame::yuv420`]) and 4:4:4 ([`Frame::full_chroma`]) alike.

use bsp_media::Frame;

/// A decoded picture in system memory: the Y plane, then U, then V, each `height` rows of
/// `width` samples (half of each, rounded up, for the chroma of 4:2:0) without padding, samples
/// above 8 bits as little-endian `u16` with the value in the low bits. The layout `ffmpeg -f
/// framemd5` hashes for `yuv420p`, `yuv444p` and their 10-bit forms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPicture {
    pub width: usize,
    pub height: usize,
    pub bit_depth: u8,
    pub full_chroma: bool,
    pub pts: i64,
    pub data: Vec<u8>,
}

impl HostPicture {
    /// Bytes per sample: 1 for 8-bit samples, 2 above.
    pub fn bytes(&self) -> usize {
        if self.bit_depth > 8 { 2 } else { 1 }
    }

    /// The size of a chroma plane in samples.
    pub fn chroma_size(&self) -> (usize, usize) {
        if self.full_chroma {
            (self.width, self.height)
        } else {
            (self.width.div_ceil(2), self.height.div_ceil(2))
        }
    }

    /// Whether `data` holds exactly the planes the shape names.
    pub fn is_whole(&self) -> bool {
        let (chroma_width, chroma_height) = self.chroma_size();
        let samples = self.width * self.height + 2 * chroma_width * chroma_height;
        self.width > 0 && self.height > 0 && self.data.len() == samples * self.bytes()
    }

    /// The picture as bsp-media's frame (module doc); `None` when it is not whole.
    pub fn into_frame(self) -> Option<Frame> {
        if !self.is_whole() {
            return None;
        }
        let Self { width, height, bit_depth, full_chroma, pts, data } = self;
        if full_chroma {
            Frame::full_chroma(width, height, bit_depth, pts, data)
        } else {
            Frame::yuv420(width, height, bit_depth, pts, data)
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::Plane;

    use super::*;

    #[test]
    fn a_yuv420_picture_keeps_its_half_size_chroma_and_odd_sizes_round_up() {
        // 3 x 3 luma, 2 x 2 chroma.
        let data: Vec<u8> = (0..9).chain([10, 11, 12, 13]).chain([20, 21, 22, 23]).collect();
        let picture =
            HostPicture { width: 3, height: 3, bit_depth: 8, full_chroma: false, pts: 7, data };
        let frame = picture.clone().into_frame().unwrap();
        assert_eq!((frame.width(), frame.height(), frame.pts()), (3, 3, 7));
        let u = frame.plane(Plane::U).unwrap();
        assert_eq!((u.width, u.height, u.data), (2, 2, &[10, 11, 12, 13][..]));
        assert_eq!(frame.plane(Plane::V).unwrap().data, [20, 21, 22, 23]);
        let short = HostPicture { data: picture.data[1..].to_vec(), ..picture };
        assert!(short.into_frame().is_none());
    }
}
