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
