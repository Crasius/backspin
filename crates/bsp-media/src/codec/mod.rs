//! The codec bytes the container must understand without decoding: AV1 OBUs and sequence
//! headers ([`av1`]), the NAL units and parameter sets of H.264 and HEVC ([`nal`]), and the AAC
//! `AudioSpecificConfig` ([`aac`]), all read through one bit reader ([`bits`]). The headers of the
//! frames themselves (`av1::frame`, `nal::h264`, `nal::hevc`) are for the graphics card's decoder.
//! [`VideoConfig`] is a video track's codec configuration for
//! any of the three codecs, and [`names`] says what a browser calls a file's codecs.

pub mod aac;
pub mod av1;
pub mod bits;
pub mod nal;
pub mod names;

#[cfg(test)]
mod tests;

use bsp_model::clip::VideoCodec;

use crate::error::Result;
use av1::{Av1Config, Chroma, ColorDescription};
use nal::NalConfig;

/// The MP4 sample of one encoded frame of `codec` as the encoder wrote it, in `scratch` where
/// the sample differs from the frame: AV1 without its temporal delimiters (the AV1 binding,
/// 2.4), HEVC and H.264 with a length before each NAL unit and without parameter sets ([`nal`],
/// Two shapes of one stream). `scratch` grows only for a frame larger than any before.
pub fn sample_of<'a>(codec: VideoCodec, frame: &'a [u8], scratch: &'a mut Vec<u8>) -> &'a [u8] {
    match codec {
        VideoCodec::Av1 => av1::strip_temporal_delimiters(frame),
        VideoCodec::Hevc | VideoCodec::H264 => {
            nal::to_sample(codec, frame, scratch);
            scratch
        }
    }
}

/// What a codec configuration says about the pictures of its stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureInfo {
    /// The size of the pictures as they are shown (after a codec's cropping).
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub chroma: Chroma,
    /// The colours the stream names (ITU-T H.273 code points); `None` when it names none.
    pub color: Option<ColorDescription>,
    pub full_range: bool,
}

/// A video track's codec configuration: the record of its sample entry (`av1C`, `hvcC` or
/// `avcC`) with what it says about the stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoConfig {
    Av1(Av1Config),
    /// HEVC or H.264.
    Nal(NalConfig),
}

impl VideoConfig {
    /// The configuration from what the encoder hands out for `codec`: the AV1 sequence header
    /// OBU, or the parameter sets of HEVC or H.264 as an Annex B byte stream.
    pub fn from_encoder(codec: VideoCodec, header: &[u8]) -> Result<Self> {
        match codec {
            VideoCodec::Av1 => Av1Config::from_sequence_header(header).map(Self::Av1),
            VideoCodec::Hevc | VideoCodec::H264 => {
                NalConfig::from_parameter_sets(codec, header).map(Self::Nal)
            }
        }
    }

    pub fn codec(&self) -> VideoCodec {
        match self {
            Self::Av1(_) => VideoCodec::Av1,
            Self::Nal(config) => config.codec(),
        }
    }

    /// The body of the sample entry's configuration box.
    pub fn record(&self) -> &[u8] {
        match self {
            Self::Av1(config) => config.record(),
            Self::Nal(config) => config.record(),
        }
    }

    pub fn info(&self) -> PictureInfo {
        match self {
            Self::Av1(config) => {
                let info = config.info();
                PictureInfo {
                    width: info.max_width,
                    height: info.max_height,
                    bit_depth: info.bit_depth,
                    chroma: info.chroma,
                    color: info.color,
                    full_range: info.full_range,
                }
            }
            Self::Nal(config) => *config.info(),
        }
    }

    /// What a decoder is fed before the first sample and after a seek, in the shape the
    /// encoder wrote: AV1's config OBUs (the sequence header), or the parameter sets of HEVC or
    /// H.264 as an Annex B byte stream.
    pub fn decoder_header(&self) -> &[u8] {
        match self {
            Self::Av1(config) => config.config_obus(),
            Self::Nal(config) => config.parameter_sets(),
        }
    }
}
