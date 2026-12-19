//! What the encoder produces, and the pure part of mapping it onto a backend: the GOP from the
//! frame rate and the rate-control plan from the user's settings.
//!
//! - Backend: the config names the backend that opens it, which the engine copies from
//!   the adapter's `EncodeSupport::backend`; `crate::Encoder::open` opens exactly that one.
//!
//! - Codec: AV1, HEVC or H.264, the same stream shape for each.
//! - GOP: one second of frames, rounded (144 at 144 fps, 60 at 59.94), closed, with an IDR key
//!   frame and its sequence header (AV1) or parameter sets (HEVC, H.264) at each start, so every
//!   second of the replay ring can be cut out without a re-encode.
//! - Rate control: `RateControl::Bitrate` is CBR at that rate, so the replay ring's byte budget
//!   holds the time it was sized for; `RateControl::Preset` is CBR at the preset's rate for the
//!   config's size and frame rate (`RatePreset::bitrate`); `RateControl::Quality` is NVENC's
//!   constant quality
//!   (VBR with no target bitrate), passed through on NVENC's scale, clamped to the codec's range
//!   \[docs: `nvEncodeAPI.h`, `targetQuality`\]: 1 to 63 for AV1, 1 to 51 for HEVC and H.264,
//!   with `RecordingSettings::QUALITY_CEILING` as its maximum.
//! - Input: NV12 for SDR (BT.709, limited range); P010 for HDR (BT.2020, PQ, limited range);
//!   AYUV for SDR in 4:4:4, HEVC only.
//! - Regions: the user's sharper regions; what they become is `crate::regions` with
//!   the backend's blocks and steps.
//! - Queue depth: the number of output slots, which bounds the frames in flight (budget 2, PL-07).
//! - Level: left to the encoder, or named ([`StreamLevel`]) by a caller whose new session
//!   continues the stream of an earlier one and so needs its sequence header byte for byte (the
//!   NVENC setup's Level). A backend that cannot open at the named level answers
//!   `EncodeError::LevelRefused`.

use bsp_model::clip::VideoCodec;
use bsp_model::control::EncoderBackend;
use bsp_model::settings::{RateControl, RecordingSettings, SharpRegions};
use bsp_model::units::{FrameRate, FrameSize};

use crate::error::EncodeError;
use crate::{nal, obu};

/// Frames in flight by default (PL-07: encoder queue depth at most 2).
pub const DEFAULT_QUEUE_DEPTH: usize = 2;
/// The most output slots an encoder takes; more only adds latency.
pub const MAX_QUEUE_DEPTH: usize = 8;

/// The texture format the encoder reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputFormat {
    /// 8-bit 4:2:0, `DXGI_FORMAT_NV12`; SDR, BT.709.
    Nv12,
    /// 10-bit 4:2:0, `DXGI_FORMAT_P010`; HDR, BT.2020 with PQ.
    P010,
    /// 8-bit 4:4:4, `DXGI_FORMAT_AYUV`; SDR, BT.709.
    Ayuv,
}

impl InputFormat {
    /// Whether the stream carries a chroma sample per pixel (4:4:4).
    pub const fn is_full_chroma(self) -> bool {
        matches!(self, Self::Ayuv)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncoderConfig {
    pub codec: VideoCodec,
    /// The texture size, which is also the output size.
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub rate_control: RateControl,
    pub format: InputFormat,
    /// Output slots: the most frames in flight before `submit` answers `Busy`.
    pub queue_depth: usize,
    /// The parts of the picture that get a finer quantizer (`crate::regions`).
    pub regions: SharpRegions,
    /// The level and tier the session opens with; `None` leaves them to the encoder (module
    /// doc, Level).
    pub level: Option<StreamLevel>,
    /// The backend that opens the session (module doc, Backend).
    pub backend: EncoderBackend,
}

/// A stream's level and tier as NVENC's config takes them: AV1's `seq_level_idx` and
/// `seq_tier`, HEVC's `general_level_idc` and `general_tier_flag`, H.264's `level_idc` with tier
/// 0 (`obu::level_and_tier`, `nal::level_and_tier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamLevel {
    pub level: u32,
    pub tier: u32,
}

impl StreamLevel {
    /// The level and tier that `header`, a sequence header (AV1) or parameter sets (HEVC, H.264)
    /// of `codec` as NVENC writes them, names.
    pub fn of_header(codec: VideoCodec, header: &[u8]) -> Result<Self, EncodeError> {
        let (level, tier) = match codec {
            VideoCodec::Av1 => {
                let (level, tier) = obu::level_and_tier(header)?;
                (u32::from(level), u32::from(tier))
            }
            VideoCodec::Hevc | VideoCodec::H264 => nal::level_and_tier(codec, header)?,
        };
        Ok(Self { level, tier })
    }
}

/// NVENC's rate control for a config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RatePlan {
    Cbr { bits_per_second: u32 },
    ConstantQuality { target: u8, max_bits_per_second: u32 },
}

impl EncoderConfig {
    /// The config the user's settings ask for, for a capture of `width` x `height` on
    /// `backend`.
    pub fn from_settings(
        settings: &RecordingSettings,
        backend: EncoderBackend,
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            codec: settings.codec,
            width,
            height,
            frame_rate: FrameRate::fps(settings.frame_rate),
            rate_control: settings.rate_control,
            format: match (settings.hdr, settings.full_chroma) {
                (true, _) => InputFormat::P010,
                (false, true) => InputFormat::Ayuv,
                (false, false) => InputFormat::Nv12,
            },
            queue_depth: DEFAULT_QUEUE_DEPTH,
            regions: settings.sharp_regions,
            level: None,
            backend,
        }
    }

    /// Frames per GOP: one second of frames, rounded, at least one.
    pub fn gop_length(&self) -> u32 {
        self.frame_rate.rounded().max(1)
    }

    pub(crate) fn rate_plan(&self) -> RatePlan {
        match self.rate_control {
            RateControl::Preset(preset) => {
                let size = FrameSize::new(self.width, self.height);
                let rate = preset.bitrate(self.codec, size, self.frame_rate.rounded());
                RatePlan::Cbr { bits_per_second: rate.as_bps() }
            }
            RateControl::Bitrate(rate) => RatePlan::Cbr { bits_per_second: rate.as_bps() },
            RateControl::Quality(q) => {
                let highest = match self.codec {
                    VideoCodec::Av1 => 63,
                    VideoCodec::Hevc | VideoCodec::H264 => 51,
                };
                RatePlan::ConstantQuality {
                    target: q.clamp(1, highest),
                    max_bits_per_second: RecordingSettings::QUALITY_CEILING.as_bps(),
                }
            }
        }
    }

    /// Rejects what every backend would reject later with a less clear status.
    pub(crate) fn validate(&self) -> Result<(), EncodeError> {
        if self.width == 0 || self.height == 0 {
            return Err(EncodeError::InvalidConfig("width and height must be above zero"));
        }
        if !self.width.is_multiple_of(2) || !self.height.is_multiple_of(2) {
            return Err(EncodeError::InvalidConfig("the input needs an even width and height"));
        }
        if self.frame_rate.num == 0 || self.frame_rate.den == 0 {
            return Err(EncodeError::InvalidConfig("the frame rate must be above zero"));
        }
        if self.queue_depth == 0 || self.queue_depth > MAX_QUEUE_DEPTH {
            return Err(EncodeError::InvalidConfig("the queue depth must be 1 to 8"));
        }
        if let RatePlan::Cbr { bits_per_second: 0 } = self.rate_plan() {
            return Err(EncodeError::InvalidConfig("the bitrate must be above zero"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::RatePreset;
    use bsp_model::units::Bitrate;

    use super::*;

    fn config() -> EncoderConfig {
        EncoderConfig::from_settings(
            &RecordingSettings::default(),
            EncoderBackend::Nvenc,
            2560,
            1440,
        )
    }

    #[test]
    fn gop_is_one_second_of_frames_rounded() {
        let mut c = config();
        assert_eq!(c.gop_length(), 144);
        c.frame_rate = FrameRate::new(60_000, 1001);
        assert_eq!(c.gop_length(), 60);
        c.frame_rate = FrameRate::new(1, 2);
        assert_eq!(c.gop_length(), 1);
    }

    #[test]
    fn settings_map_to_rate_plan_and_format() {
        let mut settings = RecordingSettings::default();
        let of = |settings: &RecordingSettings| {
            EncoderConfig::from_settings(settings, EncoderBackend::Amf, 1920, 1080)
        };
        let c = of(&settings);
        let balanced =
            RatePreset::Balanced.bitrate(VideoCodec::Av1, FrameSize::new(1920, 1080), 144);
        assert_eq!(c.rate_plan(), RatePlan::Cbr { bits_per_second: balanced.as_bps() });
        assert_eq!((c.format, c.backend), (InputFormat::Nv12, EncoderBackend::Amf));
        settings.full_chroma = true;
        assert_eq!(of(&settings).format, InputFormat::Ayuv);
        settings.hdr = true;
        settings.rate_control = RateControl::Quality(0);
        let c = of(&settings);
        let max_bits_per_second = 200_000_000;
        assert_eq!(c.rate_plan(), RatePlan::ConstantQuality { target: 1, max_bits_per_second });
        assert_eq!(c.format, InputFormat::P010);
        assert_eq!(c.codec, VideoCodec::Av1);
    }

    /// Regression: a preset was one bitrate whatever the picture the encoder opened for.
    #[test]
    fn a_preset_resolves_for_the_size_and_frame_rate_the_encoder_opens() {
        let settings = RecordingSettings::default();
        let bps = |width, height, fps| {
            let mut c =
                EncoderConfig::from_settings(&settings, EncoderBackend::Nvenc, width, height);
            c.frame_rate = FrameRate::fps(fps);
            match c.rate_plan() {
                RatePlan::Cbr { bits_per_second } => bits_per_second,
                plan @ RatePlan::ConstantQuality { .. } => panic!("{plan:?}"),
            }
        };
        assert_eq!(bps(2560, 1440, 120), 60_000_000, "Balanced's reference");
        assert!(bps(1920, 1080, 120) < bps(2560, 1440, 120));
        assert!(bps(2560, 1440, 60) < bps(2560, 1440, 120));
        assert!(bps(3840, 2160, 144) > bps(2560, 1440, 144));
    }

    #[test]
    fn the_settings_codec_is_the_configs_and_bounds_the_quality_level() {
        let mut settings =
            RecordingSettings { rate_control: RateControl::Quality(60), ..Default::default() };
        for (codec, target) in
            [(VideoCodec::Av1, 60), (VideoCodec::Hevc, 51), (VideoCodec::H264, 51)]
        {
            settings.codec = codec;
            let c = EncoderConfig::from_settings(&settings, EncoderBackend::Nvenc, 1920, 1080);
            let max_bits_per_second = 200_000_000;
            let plan = RatePlan::ConstantQuality { target, max_bits_per_second };
            assert_eq!((c.codec, c.rate_plan()), (codec, plan));
        }
    }

    /// The dispatch only (the parsers have their own tests on these headers): each codec's
    /// header goes to its codec's parser, and a header of another codec is that parser's error.
    #[test]
    fn a_header_goes_to_its_codecs_parser() {
        let av1 = [
            0x0a, 0x0e, 0x00, 0x00, 0x00, 0x42, 0xa6, 0x7f, 0xd9, 0xe0, 0x10, 0xcc, 0x80, 0x80,
            0x80, 0x82,
        ];
        let h264 = include_bytes!("../tests/fixtures/h264_1440p144_sets.bin");
        assert!(StreamLevel::of_header(VideoCodec::Av1, &av1).is_ok());
        assert!(StreamLevel::of_header(VideoCodec::H264, h264).is_ok());
        assert!(matches!(
            StreamLevel::of_header(VideoCodec::Av1, h264),
            Err(EncodeError::SequenceHeader(_))
        ));
        assert!(matches!(
            StreamLevel::of_header(VideoCodec::Hevc, &av1),
            Err(EncodeError::ParameterSets(_))
        ));
    }

    type Breakage = fn(&mut EncoderConfig);

    #[test]
    fn validate_rejects_what_no_encoder_can_take() {
        assert!(config().validate().is_ok());
        let cases: [(&str, Breakage); 5] = [
            ("odd width", |c| c.width = 2559),
            ("zero height", |c| c.height = 0),
            ("zero frame rate", |c| c.frame_rate = FrameRate::new(0, 1)),
            ("no output slot", |c| c.queue_depth = 0),
            ("zero bitrate", |c| c.rate_control = RateControl::Bitrate(Bitrate::from_bps(0))),
        ];
        for (name, break_it) in cases {
            let mut c = config();
            break_it(&mut c);
            assert!(
                matches!(c.validate(), Err(EncodeError::InvalidConfig(_))),
                "{name} was accepted"
            );
        }
    }
}
