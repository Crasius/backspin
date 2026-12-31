//! Why a clip does not decode: every case once, with the sentence the user reads in the player
//! and on the card. Nothing falls back, retries or spins.

use bsp_gpu::DeviceRemoval;
use bsp_i18n::t;
use bsp_model::clip::VideoCodec;

/// Why a decoder could not be had, or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The adapter the process decodes on is not there: the settings name a GPU that was
    /// removed, or DXGI offers only a software adapter.
    NoAdapter,
    /// The card's driver, by its version, is known to crash or to draw wrong pictures
    /// (`crate::drivers`): it is not asked for a frame.
    Driver { version: u64 },
    /// The stream is not decoded: `why` names the part.
    Refused { codec: VideoCodec, full_chroma: bool, bit_depth: u8, why: Refusal },
    /// A frame's data contradict themselves, or the order the file says: no picture comes of them. From the
    /// next keyframe on the stream may go on.
    Damaged,
    /// A call failed while decoding, with its code.
    Failed { call: &'static str, code: i64 },
}

/// Which part of the stream is not decoded: the first four by this graphics card, the others by none,
/// because what comes out would not be the video's picture (`crate::contract`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The codec at all.
    Codec,
    /// The codec in 4:4:4.
    FullChroma,
    /// The codec at the stream's bit depth.
    BitDepth,
    /// The picture's size.
    Size,
    /// Colours stored neither in 4:2:0 nor in 4:4:4.
    Chroma,
    /// Pictures that are never shown, or stored in an order their codec does not have.
    Order,
    /// A picture that is shown at another size than it has.
    Crop,
    /// Pictures of another size, format or colours on the way.
    Changes,
    /// A tool of the codec that no card is told about here: interlaced pictures, for one.
    Kind,
}

const fn codec_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::Av1 => "AV1",
        VideoCodec::Hevc => "HEVC",
        VideoCodec::H264 => "H.264",
    }
}

impl DecodeError {
    /// The sentence the user reads: what is wrong and what helps, without codes.
    pub fn sentence(&self) -> &'static str {
        match *self {
            Self::NoAdapter => t!("decode.no_adapter"),
            Self::Driver { .. } => t!("decode.driver"),
            Self::Refused { codec, why, .. } => refusal_sentence(codec, why),
            Self::Damaged => t!("decode.damaged"),
            Self::Failed { .. } => t!("decode.failed"),
        }
    }

    /// Whether the decoder failed on the way rather than refusing the clip: a player skips on
    /// after such a sample, a still fails.
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Damaged | Self::Failed { .. })
    }

    /// Whether the graphics card went away meanwhile, because its driver was updated or reset: nothing is
    /// wrong with the clip, and another decoder may take it.
    pub fn is_lost_card(&self) -> bool {
        let Self::Failed { code, .. } = *self else { return false };
        let removal = i32::try_from(code).ok().and_then(DeviceRemoval::from_code);
        removal.is_some_and(|removal| !matches!(removal, DeviceRemoval::Other(_)))
    }
}

/// The sentence of a refusal; each one is a text of its own, so the player's and the card's
/// reasons stay `&'static str`.
fn refusal_sentence(codec: VideoCodec, why: Refusal) -> &'static str {
    match (why, codec) {
        (Refusal::Size, _) => t!("refused.size"),
        (Refusal::Chroma, _) => t!("refused.colors"),
        (Refusal::Order, _) => t!("refused.order"),
        (Refusal::Crop, _) => t!("refused.crop"),
        (Refusal::Changes, _) => t!("refused.changes"),
        (Refusal::Kind, _) => t!("refused.kind"),
        (Refusal::Codec, VideoCodec::Av1) => t!("refused.av1.codec"),
        (Refusal::Codec, VideoCodec::Hevc) => t!("refused.hevc.codec"),
        (Refusal::Codec, VideoCodec::H264) => t!("refused.h264.codec"),
        (Refusal::FullChroma, VideoCodec::Av1) => t!("refused.av1.chroma"),
        (Refusal::FullChroma, VideoCodec::Hevc) => t!("refused.hevc.chroma"),
        (Refusal::FullChroma, VideoCodec::H264) => t!("refused.h264.chroma"),
        (Refusal::BitDepth, VideoCodec::Av1) => t!("refused.av1.depth"),
        (Refusal::BitDepth, VideoCodec::Hevc) => t!("refused.hevc.depth"),
        (Refusal::BitDepth, VideoCodec::H264) => t!("refused.h264.depth"),
    }
}

impl std::fmt::Display for DecodeError {
    /// The technical wording, for the log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => f.write_str("the adapter to decode on is not there"),
            Self::Driver { version } => {
                write!(f, "the driver {version:#018x} is known to decode wrong or to crash")
            }
            Self::Refused { codec, full_chroma, bit_depth, why } => {
                let chroma = if *full_chroma { "4:4:4" } else { "4:2:0" };
                let codec = codec_name(*codec);
                write!(f, "the decoder refuses {codec} {chroma} at {bit_depth} bits: {why:?}")
            }
            Self::Damaged => f.write_str("the stream contradicts itself"),
            Self::Failed { call, code } => write!(f, "{call} failed with {code}"),
        }
    }
}

impl std::error::Error for DecodeError {}
