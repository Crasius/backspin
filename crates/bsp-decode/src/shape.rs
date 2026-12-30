//! What a clip asks of a decoder ([`Shape`]).

use bsp_media::VideoConfig;
use bsp_media::codec::av1::Chroma;
use bsp_model::clip::VideoCodec;

use crate::error::{DecodeError, Refusal};

/// The clip's video as a decoder needs to know it before the first sample: from the record of its
/// sample entry (`av1C`, `hvcC` or `avcC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    /// 4:4:4: a chroma sample per pixel; 4:2:0 otherwise.
    pub full_chroma: bool,
}

impl Shape {
    pub(crate) fn of(config: &VideoConfig) -> Self {
        let info = config.info();
        Self {
            codec: config.codec(),
            width: info.width,
            height: info.height,
            bit_depth: info.bit_depth,
            full_chroma: info.chroma == Chroma::Yuv444,
        }
    }

    /// That `why` keeps a stream of this shape from being decoded.
    pub(crate) fn refused(&self, why: Refusal) -> DecodeError {
        let Self { codec, full_chroma, bit_depth, .. } = *self;
        DecodeError::Refused { codec, full_chroma, bit_depth, why }
    }
}
