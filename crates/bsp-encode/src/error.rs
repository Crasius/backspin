//! The encoder's typed errors, the same for every backend. A failed runtime call carries
//! the backend, the call's name, the status as the runtime names it ([`BackendStatus`]: an
//! `NVENCSTATUS`, an `AMF_RESULT` or an `mfxStatus`) and the runtime's own message
//! where it has one, so a health report (PL-09) says what failed without a debugger. The cases a
//! user can act on (a missing or old driver, a codec the GPU lacks, no free session, an
//! unsupported size) have their own variants, and so have the two refusals the engine answers
//! without knowing a vendor's status: a level the open cannot keep ([`EncodeError::LevelRefused`])
//! and a live change the session cannot take ([`EncodeError::RateChangeNeedsReopen`]).
//!
//! The user's cases read in the language in use, the others in English, because a runtime's own
//! message has no other. The log writes an error's `Debug`, which is the same in every language.

use bsp_i18n::t;
use bsp_model::clip::VideoCodec;
use bsp_model::control::EncoderBackend;
pub use bsp_sdk::BackendStatus;
use bsp_sdk::RuntimeError;

use crate::packet::InputId;

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    /// The backend's runtime library could not be loaded (for NVENC: no NVIDIA driver).
    #[error("{}", t!("runtime.missing", backend = .backend.label(), detail))]
    RuntimeMissing { backend: EncoderBackend, detail: String },
    #[error("{}", t!("runtime.no_entry", backend = .backend.label(), name = *name))]
    EntryPointMissing { backend: EncoderBackend, name: &'static str },
    #[error("{}", t!("runtime.too_old", backend = .backend.label(), detail))]
    DriverTooOld { backend: EncoderBackend, detail: String },
    #[error("{}", t!("encoder.none", backend = .backend.label(), status = status.to_string()))]
    NoEncoder { backend: EncoderBackend, status: BackendStatus },
    /// The GPU's vendor has no native encoder SDK Backspin records through (NVIDIA, AMD and
    /// Intel only, no fallback).
    #[error("{}", t!("encoder.vendor", vendor = format!("{vendor:#06x}")))]
    NoBackend { vendor: u32 },
    /// The driver refused a new session. An NVIDIA driver whose sessions are all taken reports it
    /// as out of memory [untested: what `FFmpeg` and OBS issue reports describe].
    #[error(
        "{}",
        t!("encoder.no_session", backend = .backend.label(), status = status.to_string())
    )]
    NoSessionAvailable { backend: EncoderBackend, status: BackendStatus },
    #[error("{}", t!("encoder.codec", codec = .0.label()))]
    CodecUnsupported(VideoCodec),
    /// The GPU's encoder has no 10-bit encode for the codec, or the codec is H.264, which Backspin
    /// records in 8-bit only (our own rule).
    #[error("{}", t!("encoder.ten_bit", codec = .0.label()))]
    TenBitUnsupported(VideoCodec),
    /// The GPU's encoder has no 4:4:4 encode for the codec, or the codec is not one Backspin
    /// records in 4:4:4 (HEVC only).
    #[error("{}", t!("encoder.chroma", codec = .0.label()))]
    FullChromaUnsupported(VideoCodec),
    #[error(
        "{}",
        t!(
            "encoder.size",
            codec = codec.label(),
            least = format!("{min_width}x{min_height}"),
            most = format!("{max_width}x{max_height}"),
            size = format!("{width}x{height}")
        )
    )]
    SizeUnsupported {
        codec: VideoCodec,
        width: u32,
        height: u32,
        min_width: u32,
        min_height: u32,
        max_width: u32,
        max_height: u32,
    },
    /// The open failed while the config named a level (`EncoderConfig::level`): the backend
    /// refused that level for the config's size, frame rate and bitrate. The caller opens again
    /// without the level; where the level was not the cause, that open shows the real one.
    #[error("{} did not open at the named level: {detail}", .backend.label())]
    LevelRefused { backend: EncoderBackend, detail: String },
    /// The running session cannot take the new rate control; the session goes on with the one it
    /// had, and only a new session gets the new one.
    #[error("{} cannot take the rate control in its session: {detail}", .backend.label())]
    RateChangeNeedsReopen { backend: EncoderBackend, detail: String },
    #[error("invalid encoder configuration: {0}")]
    InvalidConfig(&'static str),
    #[error("the texture does not fit the encoder: {0}")]
    InputMismatch(String),
    #[error("{0:?} is not registered with this encoder")]
    UnknownInput(InputId),
    #[error("{call} ({}) failed with {status}: {detail}", .backend.label())]
    Backend { backend: EncoderBackend, call: &'static str, status: BackendStatus, detail: String },
    #[error("{call} failed: {detail}")]
    Win32 { call: &'static str, detail: String },
    #[error("the encoder did not finish within {millis} ms")]
    Timeout { millis: u32 },
    #[error("the encoder's sequence header does not read: {0}")]
    SequenceHeader(#[from] crate::obu::ObuError),
    #[error("the encoder's parameter sets do not read: {0}")]
    ParameterSets(#[from] crate::nal::NalError),
    /// A packet or header of a session whose stream goes through the shaper (`crate::shape`,
    /// oneVPL) does not have the stream's shape, or the session named no header.
    #[error("the encoder's stream does not read: {0}")]
    Stream(String),
}

impl EncodeError {
    /// `backend`'s error for a runtime of `bsp_sdk` that did not load (AMF, oneVPL).
    pub(crate) fn runtime(backend: EncoderBackend, error: RuntimeError) -> Self {
        match error {
            RuntimeError::Missing { detail } => Self::RuntimeMissing { backend, detail },
            RuntimeError::EntryPointMissing { name } => Self::EntryPointMissing { backend, name },
            RuntimeError::TooOld { detail } => Self::DriverTooOld { backend, detail },
            RuntimeError::Call { call, status, detail } => {
                Self::Backend { backend, call, status, detail }
            }
            RuntimeError::Win32 { call, detail } => Self::Win32 { call, detail },
        }
    }

    /// Whether the error, of a texture that was to be registered, is about the texture: the encoder
    /// had the memory and the device it needs. Every other answer counts, because which one a card
    /// gives that does not take a texture is written nowhere.
    pub fn is_about_the_texture(&self) -> bool {
        match self {
            Self::InputMismatch(_) => true,
            Self::Backend { status, .. } => !matches!(
                status.name,
                "NV_ENC_ERR_OUT_OF_MEMORY"
                    | "NV_ENC_ERR_DEVICE_NOT_EXIST"
                    | "NV_ENC_ERR_INVALID_DEVICE"
                    | "NV_ENC_ERR_INVALID_ENCODERDEVICE"
            ),
            _ => false,
        }
    }

    /// Whether the error says the GPU cannot record at all, or not this stream: no runtime, no
    /// encoder, no free session, not this codec or size. Anything else is a failure of a session
    /// that could run.
    pub fn is_unavailable(&self) -> bool {
        matches!(
            self,
            Self::RuntimeMissing { .. }
                | Self::EntryPointMissing { .. }
                | Self::DriverTooOld { .. }
                | Self::NoEncoder { .. }
                | Self::NoBackend { .. }
                | Self::NoSessionAvailable { .. }
                | Self::CodecUnsupported(_)
                | Self::SizeUnsupported { .. }
        )
    }
}
