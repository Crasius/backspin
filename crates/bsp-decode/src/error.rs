//! Why a clip does not decode: every case once, with the sentence the user reads in the player
//! and on the card. Nothing falls back, retries or spins.

use bsp_model::clip::VideoCodec;

use crate::gpu::Backend;

/// Why a decoder could not be had, or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The adapter the process decodes on is not there: the settings name a GPU that was
    /// removed, or DXGI offers only a software adapter.
    NoAdapter,
    /// A GPU of a vendor without an SDK of ours (PCI vendor id).
    NoBackend { vendor: u32 },
    /// The vendor's runtime is missing or too old.
    Runtime(RuntimeState),
    /// The decoder's capabilities do not take the stream.
    Refused { codec: VideoCodec, full_chroma: bool, bit_depth: u8, why: Refusal },
    /// A call of the vendor's runtime failed while decoding.
    Failed { backend: Backend, call: &'static str, code: i64 },
}

/// What is wrong with the vendor's runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeState {
    /// Its library did not load: no driver of this vendor, or a build without its decoder.
    Missing,
    /// The driver lacks an entry point we call: too old.
    TooOld(&'static str),
    /// The runtime loaded and refused to start, with its own code (`cuInit`'s 100: no device).
    Init(i64),
}

/// Which part of the stream the decoder does not take.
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
            Self::NoAdapter => "Backspin found no graphics card to decode the video on.",
            Self::NoBackend { .. } => {
                "This computer's graphics card has no video decoder Backspin can use."
            }
            Self::Runtime(_) => "Update the graphics driver to play clips.",
            Self::Refused { codec, why, .. } => refusal_sentence(codec, why),
            Self::Failed { .. } => "The graphics card's decoder failed.",
        }
    }

    /// Whether the decoder failed on the way rather than refusing the clip: a player skips on
    /// after such a sample, a still fails.
    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failed { .. })
    }
}

/// The sentence of a refusal; each one is a fixed text, so the player's and the card's reasons
/// stay `&'static str`.
const fn refusal_sentence(codec: VideoCodec, why: Refusal) -> &'static str {
    match (why, codec) {
        (Refusal::Size, _) => "This graphics card cannot decode a picture this large.",
        (Refusal::Codec, VideoCodec::Av1) => "This graphics card cannot decode AV1.",
        (Refusal::Codec, VideoCodec::Hevc) => "This graphics card cannot decode HEVC.",
        (Refusal::Codec, VideoCodec::H264) => "This graphics card cannot decode H.264.",
        (Refusal::FullChroma, VideoCodec::Av1) => "This graphics card cannot decode AV1 in 4:4:4.",
        (Refusal::FullChroma, VideoCodec::Hevc) => {
            "This graphics card cannot decode HEVC in 4:4:4."
        }
        (Refusal::FullChroma, VideoCodec::H264) => {
            "This graphics card cannot decode H.264 in 4:4:4."
        }
        (Refusal::BitDepth, VideoCodec::Av1) => "This graphics card cannot decode 10-bit AV1.",
        (Refusal::BitDepth, VideoCodec::Hevc) => "This graphics card cannot decode 10-bit HEVC.",
        (Refusal::BitDepth, VideoCodec::H264) => "This graphics card cannot decode 10-bit H.264.",
    }
}

impl std::fmt::Display for DecodeError {
    /// The technical wording, for the log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => f.write_str("the adapter to decode on is not there"),
            Self::NoBackend { vendor } => {
                write!(f, "no decoder of ours for GPU vendor {vendor:#06x}")
            }
            Self::Runtime(RuntimeState::Missing) => {
                f.write_str("the decoder's runtime did not load")
            }
            Self::Runtime(RuntimeState::TooOld(entry)) => {
                write!(f, "the driver has no {entry}: too old")
            }
            Self::Runtime(RuntimeState::Init(code)) => {
                write!(f, "the decoder's runtime did not start ({code})")
            }
            Self::Refused { codec, full_chroma, bit_depth, why } => {
                let chroma = if *full_chroma { "4:4:4" } else { "4:2:0" };
                let codec = codec_name(*codec);
                write!(f, "the decoder refuses {codec} {chroma} at {bit_depth} bits: {why:?}")
            }
            Self::Failed { backend, call, code } => {
                write!(f, "{backend:?}: {call} failed with {code}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_refusal_reads_as_a_plain_sentence_naming_what_the_card_lacks() {
        let refused =
            |codec, why| DecodeError::Refused { codec, full_chroma: false, bit_depth: 8, why };
        let cases = [
            (refused(VideoCodec::Av1, Refusal::Codec), "This graphics card cannot decode AV1."),
            (
                refused(VideoCodec::Hevc, Refusal::FullChroma),
                "This graphics card cannot decode HEVC in 4:4:4.",
            ),
            (
                refused(VideoCodec::H264, Refusal::BitDepth),
                "This graphics card cannot decode 10-bit H.264.",
            ),
            (
                refused(VideoCodec::Av1, Refusal::Size),
                "This graphics card cannot decode a picture this large.",
            ),
            (
                DecodeError::NoBackend { vendor: 0x1414 },
                "This computer's graphics card has no video decoder Backspin can use.",
            ),
            (
                DecodeError::Runtime(RuntimeState::Missing),
                "Update the graphics driver to play clips.",
            ),
            (
                DecodeError::Failed {
                    backend: Backend::Nvdec,
                    call: "cuvidCreateDecoder",
                    code: 999,
                },
                "The graphics card's decoder failed.",
            ),
        ];
        for (error, sentence) in cases {
            assert_eq!(error.sentence(), sentence, "{error}");
            assert!(!error.sentence().contains('('), "no codes: {error:?}");
        }
    }
}
