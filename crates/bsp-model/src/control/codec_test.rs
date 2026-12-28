//! What the recorder's codec test found: a driver can offer a codec and still fail it, so the
//! recorder tries each one on the graphics card it records on (`bsp-recorder`'s `control`,
//! submodule `codecs`) and keeps what came out per card and driver version ([`TestedGpu`]).
//!
//! The results travel with what the encoder offers ([`EncodeSupport::tests`]), so the recorder's
//! choice of a codec and the settings' words read the same ones: a broken codec falls back as a
//! missing one does ([`EncodeSupport::resolve`]), and the user's setting stays, so the codec
//! comes back by itself once it passes.
//!
//! [`EncodeSupport::tests`]: crate::control::EncodeSupport::tests
//! [`EncodeSupport::resolve`]: crate::control::EncodeSupport::resolve

use serde::{Deserialize, Serialize};

use crate::clip::VideoCodec;

/// What a codec does on a graphics card, as tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodecVerdict {
    /// It recorded the test picture and played it back.
    Works,
    /// The graphics card does not offer it: nothing is wrong.
    Missing,
    /// The card offers it, but recording it failed.
    RecordingFailed,
    /// It recorded, but the recording does not play back as it was.
    PlaybackFailed,
}

impl CodecVerdict {
    pub const fn is_broken(self) -> bool {
        matches!(self, Self::RecordingFailed | Self::PlaybackFailed)
    }
}

/// The verdicts of one graphics card; `None` for a codec that was not tried.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodecTests {
    pub av1: Option<CodecVerdict>,
    pub hevc: Option<CodecVerdict>,
    pub h264: Option<CodecVerdict>,
    /// The codec under test now. Its verdict and the later ones are the last test's until this
    /// one replaces them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running: Option<VideoCodec>,
}

impl CodecTests {
    pub const fn of(self, codec: VideoCodec) -> Option<CodecVerdict> {
        match codec {
            VideoCodec::Av1 => self.av1,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::H264 => self.h264,
        }
    }

    pub const fn set(&mut self, codec: VideoCodec, verdict: CodecVerdict) {
        let slot = match codec {
            VideoCodec::Av1 => &mut self.av1,
            VideoCodec::Hevc => &mut self.hevc,
            VideoCodec::H264 => &mut self.h264,
        };
        *slot = Some(verdict);
    }

    pub fn is_broken(self, codec: VideoCodec) -> bool {
        self.of(codec).is_some_and(CodecVerdict::is_broken)
    }

    /// Whether every codec was tried.
    pub const fn is_complete(self) -> bool {
        self.av1.is_some() && self.hevc.is_some() && self.h264.is_some()
    }
}

/// The verdicts of the graphics card `gpu` with the driver version `driver`, as
/// [`GpuInfo`](crate::control::GpuInfo) names them. Another driver version is another answer; one
/// Windows does not name (0) is told apart from no other, so only a test by hand renews it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestedGpu {
    pub gpu: String,
    pub driver: u64,
    pub tests: CodecTests,
}

impl TestedGpu {
    pub fn is_about(&self, name: &str, driver: u64) -> bool {
        self.gpu == name && self.driver == driver
    }

    /// What `known` holds about the GPU `name` with `driver`.
    pub fn tests_of(known: &[Self], name: &str, driver: u64) -> CodecTests {
        let about = known.iter().find(|tested| tested.is_about(name, driver));
        about.map_or_else(CodecTests::default, |tested| tested.tests)
    }
}
