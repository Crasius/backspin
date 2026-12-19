//! The recording settings' own arithmetic: the ranges its values are clamped into, the quality
//! presets, and what a replay buffer and an hour of play cost in bytes, the
//! numbers the engine's ring runs on (`bsp-engine`, `config`, Ring budget) and the settings page
//! names. Every number here is our own.
//!
//! - **Presets** ([`RatePreset`]): a preset is stored as itself ([`RateControl::Preset`]) and
//!   becomes a constant bitrate where the picture is known: the encoder resolves it for the size it
//!   opens and its frame rate (`bsp-encode`, `EncoderConfig::rate_plan`). The bitrate at the
//!   reference picture (2560 x 1440 at 120 fps) is the knee of quality over
//!   size per codec; another picture scales it by its pixels and its frame rate, each to the power
//!   0.7 that kept the same VMAF on 1080p and on 60 fps (measured; 2160p and above 120 fps
//!   extrapolate). H.264 needs about a third more than AV1 and HEVC for the same picture.
//! - **Budgets** plan the most a setting may take before the picture is known
//!   ([`RecordingSettings::planned_bitrate`]): a preset at [`RecordingSettings::PLANNED_NATIVE`]
//!   for "Same as the game", constant quality at its maximum. The ring takes blocks as packets
//!   come and holds the buffer length, so a budget above the real rate costs no RAM.
//! - **An hour of play** ([`RecordingSettings::expected_bitrate`]) names what a setting is
//!   expected to take on a known picture: a preset resolved for it, and constant quality by its
//!   level from the rates measured on both clips, at most its maximum. Constant quality's size
//!   follows the picture's detail as well, so that number is an estimate.

use serde::{Deserialize, Serialize};

use super::{AudioSettings, OutputResolution, RateControl, RecordingSettings};
use crate::clip::VideoCodec;
use crate::time::TimeSpan;
use crate::units::{Bitrate, ByteSize, FrameSize};

/// The picture the presets and constant quality's rates were measured on (module doc).
const REFERENCE_PIXELS: f64 = 2560.0 * 1440.0;
const REFERENCE_FPS: f64 = 120.0;
/// How a preset's rate follows the pixels and the frame rate: the powers that kept VMAF's 5th
/// percentile on both clips (module doc).
const SIZE_POWER: f64 = 0.7;
const FPS_POWER: f64 = 0.7;
/// How constant quality's rate follows them: the powers of the measured rates.
const QUALITY_SIZE_POWER: f64 = 0.95;
const QUALITY_FPS_POWER: f64 = 0.8;
/// The bitrate range a preset resolves into, as the bitrate slider's.
const PRESET_MBPS: (f64, f64) = (5.0, 400.0);

/// The rate factor of `size` at `fps` against the reference picture with the powers `size_power`
/// and `fps_power` (module doc, Presets).
fn picture_factor(size: FrameSize, fps: u32, (size_power, fps_power): (f64, f64)) -> f64 {
    let pixels = f64::from(size.width) * f64::from(size.height);
    (pixels / REFERENCE_PIXELS).powf(size_power)
        * (f64::from(fps.max(1)) / REFERENCE_FPS).powf(fps_power)
}

/// A named quality: a bitrate per codec at the reference picture (module doc, Presets).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RatePreset {
    /// The default: VMAF about 93 in the 5th percentile on the hardest clip measured.
    Balanced,
    /// VMAF 98 and more in the 5th percentile on the hardest clip measured.
    NearLossless,
}

impl RatePreset {
    pub const ALL: [Self; 2] = [Self::Balanced, Self::NearLossless];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Balanced => "Balanced",
            Self::NearLossless => "Near lossless",
        }
    }

    /// The bitrate at the reference picture for `codec`, in Mbit/s.
    const fn reference_mbps(self, codec: VideoCodec) -> u32 {
        match (self, codec) {
            (Self::Balanced, VideoCodec::Av1 | VideoCodec::Hevc) => 60,
            (Self::Balanced, VideoCodec::H264) => 80,
            (Self::NearLossless, VideoCodec::Av1 | VideoCodec::Hevc) => 100,
            (Self::NearLossless, VideoCodec::H264) => 150,
        }
    }

    /// The constant bitrate of this preset for `codec` on a picture of `size` at `fps`, in whole
    /// Mbit/s.
    pub fn bitrate(self, codec: VideoCodec, size: FrameSize, fps: u32) -> Bitrate {
        let factor = picture_factor(size, fps, (SIZE_POWER, FPS_POWER));
        let mbps = f64::from(self.reference_mbps(codec)) * factor;
        mbps_of(mbps.round().clamp(PRESET_MBPS.0, PRESET_MBPS.1))
    }
}

/// `mbps`, a whole number within the preset range, as a bitrate.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole and in range")]
fn mbps_of(mbps: f64) -> Bitrate {
    Bitrate::from_mbps(mbps as u32)
}

impl RateControl {
    /// The highest constant quality number the user sees, for level 1.
    pub const TOP_SCORE: u8 = 51;

    /// The number the user sees for constant quality's `level`: higher is sharper and larger,
    /// like a bitrate (level 1, NVENC's best, is [`Self::TOP_SCORE`]; level 51 is 1).
    pub const fn score(level: u8) -> u8 {
        (Self::TOP_SCORE + 1).saturating_sub(level)
    }

    /// The level of the number `score` the user picked ([`Self::score`]).
    pub const fn level_of(score: u8) -> u8 {
        (Self::TOP_SCORE + 1).saturating_sub(score)
    }
}

/// Constant quality's measured rate at the reference picture, both clips' mean: a level, its
/// rate in Mbit/s, and how many levels halve it (module doc, An hour of play).
const fn quality_curve(codec: VideoCodec) -> (f64, f64, f64) {
    match codec {
        VideoCodec::Av1 => (28.0, 81.0, 8.0),
        VideoCodec::Hevc => (22.0, 100.0, 6.0),
        VideoCodec::H264 => (22.0, 114.0, 5.5),
    }
}

impl RecordingSettings {
    /// The settings with every value clamped into its range, the clip lengths within the replay
    /// buffer.
    pub(super) fn normalized(mut self) -> Self {
        self.frame_rate = self.frame_rate.clamp(30, 240);
        self.replay_buffer =
            self.replay_buffer.clamp(TimeSpan::from_secs(15), TimeSpan::from_secs(20 * 60));
        self.clip_length = self.clip_length.clamp(TimeSpan::from_secs(5), self.replay_buffer);
        self.short_clip_length =
            self.short_clip_length.clamp(TimeSpan::from_secs(5), self.clip_length);
        self.rate_control = match self.rate_control {
            RateControl::Bitrate(b) => {
                RateControl::Bitrate(b.clamp(Bitrate::from_mbps(5), Bitrate::from_mbps(400)))
            }
            RateControl::Quality(q) => RateControl::Quality(q.clamp(1, 51)),
            preset @ RateControl::Preset(_) => preset,
        };
        self.sharp_regions = self.sharp_regions.normalized();
        self
    }

    /// Constant quality's most: NVENC's constant quality runs as VBR with this maximum
    /// (`bsp-encode`'s setup; without one the driver held HEVC at 32 Mbit/s whatever the level),
    /// and the budgets plan with it. AMF and oneVPL
    /// hold a fixed quantizer with no maximum, so there it is an assumption.
    pub const QUALITY_CEILING: Bitrate = Bitrate::from_mbps(200);
    /// The game's picture the budgets plan a preset for before it is known (module doc,
    /// Budgets).
    pub const PLANNED_NATIVE: FrameSize = FrameSize::new(3840, 2160);
    /// A replay buffer's byte budget over its nominal bytes, in percent (our own): keyframe
    /// peaks and the ring's block tails.
    pub const BUFFER_HEADROOM_PERCENT: u64 = 125;

    /// The recorded picture's size when the game's is `native`: the game's own, or scaled to
    /// the chosen height with the game's aspect ratio.
    pub fn output_size(&self, native: FrameSize) -> FrameSize {
        match self.resolution {
            OutputResolution::Native => native,
            OutputResolution::Height(height) => {
                let width =
                    u64::from(height) * u64::from(native.width) / u64::from(native.height.max(1));
                FrameSize::new(u32::try_from(width).unwrap_or(u32::MAX) & !1, height)
            }
        }
    }

    /// The video bitrate the budgets plan with (module doc, Budgets).
    pub fn planned_bitrate(&self) -> Bitrate {
        match self.rate_control {
            RateControl::Preset(preset) => {
                let size = self.output_size(Self::PLANNED_NATIVE);
                preset.bitrate(self.codec, size, self.frame_rate)
            }
            RateControl::Bitrate(rate) => rate,
            RateControl::Quality(_) => Self::QUALITY_CEILING,
        }
    }

    /// The video bitrate this records at when the game's picture is `native` (module doc, An
    /// hour of play).
    pub fn expected_bitrate(&self, native: FrameSize) -> Bitrate {
        let size = self.output_size(native);
        match self.rate_control {
            RateControl::Preset(preset) => preset.bitrate(self.codec, size, self.frame_rate),
            RateControl::Bitrate(rate) => rate,
            RateControl::Quality(level) => {
                let (at, mbps, halving) = quality_curve(self.codec);
                let rate = mbps
                    * 2f64.powf((at - f64::from(level)) / halving)
                    * picture_factor(
                        size,
                        self.frame_rate,
                        (QUALITY_SIZE_POWER, QUALITY_FPS_POWER),
                    );
                mbps_of(rate.round().clamp(1.0, 400.0)).min(Self::QUALITY_CEILING)
            }
        }
    }

    /// The preset the rate control is, if any.
    pub const fn preset(&self) -> Option<RatePreset> {
        match self.rate_control {
            RateControl::Preset(preset) => Some(preset),
            _ => None,
        }
    }

    /// The bytes `span` of `video` takes with the tracks of `audio` (the game's always,
    /// and each optional one turned on), without headroom.
    pub fn bytes_over(video: Bitrate, audio: &AudioSettings, span: TimeSpan) -> ByteSize {
        let tracks: u64 = 1 + u64::from(audio.system) + u64::from(audio.microphone);
        let audio_bytes = audio.bitrate.bytes_over(span).as_bytes();
        let video = video.bytes_over(span).as_bytes();
        ByteSize::from_bytes(video.saturating_add(audio_bytes.saturating_mul(tracks)))
    }

    /// The byte budget of a replay buffer that holds `span` of this video with the tracks of
    /// `audio`, headroom included. The engine's ring runs on it and the settings name it, so
    /// both say one number.
    pub fn buffer_bytes(&self, audio: &AudioSettings, span: TimeSpan) -> ByteSize {
        let nominal = Self::bytes_over(self.planned_bitrate(), audio, span).as_bytes();
        ByteSize::from_bytes(nominal.saturating_mul(Self::BUFFER_HEADROOM_PERCENT) / 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    const QHD: FrameSize = FrameSize::new(2560, 1440);
    const FHD: FrameSize = FrameSize::new(1920, 1080);
    const UHD: FrameSize = FrameSize::new(3840, 2160);

    #[test]
    fn a_buffers_bytes_follow_the_bitrate_the_span_and_the_tracks_with_headroom() {
        let mut settings = Settings::default();
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(80));
        settings.audio.bitrate = Bitrate::from_kbps(160);
        (settings.audio.system, settings.audio.microphone) = (false, false);
        let (recording, audio) = (&settings.recording, &settings.audio);
        // 80 Mbit/s and 160 kbit/s over 60 s: 600 MB + 1.2 MB, times 1.25.
        let minute = recording.buffer_bytes(audio, TimeSpan::from_secs(60));
        assert_eq!(minute, ByteSize::from_bytes(751_500_000));
        let nominal = RecordingSettings::bytes_over(Bitrate::from_mbps(80), audio, span(60));
        assert_eq!(nominal.as_bytes(), 601_200_000);
        let game = recording.buffer_bytes(audio, TimeSpan::from_secs(75 * 60));
        assert_eq!(game, ByteSize::from_bytes(75 * 751_500_000), "a match of 75 min");

        settings.audio.system = true;
        settings.audio.microphone = true;
        let three = settings.recording.buffer_bytes(&settings.audio, TimeSpan::from_secs(60));
        assert_eq!(three, ByteSize::from_bytes(754_500_000), "three audio tracks");
    }

    fn span(secs: i64) -> TimeSpan {
        TimeSpan::from_secs(secs)
    }

    #[test]
    fn a_preset_is_its_reference_rate_on_the_reference_picture() {
        let at = |preset: RatePreset, codec| preset.bitrate(codec, QHD, 120).as_bps() / 1_000_000;
        assert_eq!(at(RatePreset::Balanced, VideoCodec::Av1), 60);
        assert_eq!(at(RatePreset::Balanced, VideoCodec::H264), 80);
        assert_eq!(at(RatePreset::NearLossless, VideoCodec::Hevc), 100);
        assert_eq!(at(RatePreset::NearLossless, VideoCodec::H264), 150);
    }

    /// Regression: the presets were one bitrate whatever the picture, so 1080p at 60 fps
    /// recorded as many bytes as 1440p at 120.
    #[test]
    fn a_preset_follows_the_pictures_size_and_frame_rate() {
        for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
            for preset in RatePreset::ALL {
                let mut last = Bitrate::from_bps(0);
                for size in [FHD, QHD, UHD] {
                    let mut by_fps = Bitrate::from_bps(0);
                    for fps in [30, 60, 120, 144, 240] {
                        let rate = preset.bitrate(codec, size, fps);
                        assert!(rate > by_fps, "{codec:?} {preset:?} {size} {fps}");
                        assert!((5..=400).contains(&(rate.as_bps() / 1_000_000)));
                        by_fps = rate;
                    }
                    let at_60 = preset.bitrate(codec, size, 60);
                    assert!(at_60 > last, "{codec:?} {preset:?} {size}");
                    last = at_60;
                }
                for (size, fps) in [(FHD, 60), (QHD, 144), (UHD, 120)] {
                    let [balanced, lossless] = RatePreset::ALL.map(|p| p.bitrate(codec, size, fps));
                    assert!(balanced < lossless, "{codec:?} {size} {fps}");
                }
            }
        }
    }

    #[test]
    fn a_budget_plans_a_preset_for_the_largest_picture_and_quality_at_its_most() {
        let mut recording = RecordingSettings::default();
        let fps = recording.frame_rate;
        let planned = RatePreset::Balanced.bitrate(VideoCodec::Av1, UHD, fps);
        assert_eq!(recording.planned_bitrate(), planned, "Same as the game plans 2160p");
        recording.resolution = OutputResolution::Height(1080);
        let at_1080 = RatePreset::Balanced.bitrate(VideoCodec::Av1, FHD, fps);
        assert_eq!(recording.planned_bitrate(), at_1080);
        for level in [1, 20, 40] {
            recording.rate_control = RateControl::Quality(level);
            assert_eq!(recording.planned_bitrate(), RecordingSettings::QUALITY_CEILING);
        }
    }

    /// Regression: constant quality named its maximum whatever the level.
    #[test]
    fn an_expected_rate_follows_the_quality_level_and_the_picture() {
        let mut recording =
            RecordingSettings { codec: VideoCodec::Hevc, frame_rate: 120, ..Default::default() };
        let mut last = Bitrate::from_bps(0);
        for level in [40, 34, 28, 22] {
            recording.rate_control = RateControl::Quality(level);
            let rate = recording.expected_bitrate(QHD);
            assert!(rate > last && rate < RecordingSettings::QUALITY_CEILING, "{level}");
            last = rate;
        }
        recording.rate_control = RateControl::Quality(1);
        assert_eq!(recording.expected_bitrate(QHD), RecordingSettings::QUALITY_CEILING);
        recording.rate_control = RateControl::Quality(28);
        assert!(recording.expected_bitrate(FHD) < recording.expected_bitrate(QHD));
        // A bitrate of the user's own is that bitrate on every picture.
        recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(45));
        assert_eq!(recording.expected_bitrate(FHD), Bitrate::from_mbps(45));
        assert_eq!(recording.expected_bitrate(UHD), Bitrate::from_mbps(45));
    }

    #[test]
    fn a_chosen_height_keeps_the_games_aspect_ratio() {
        let recording =
            RecordingSettings { resolution: OutputResolution::Height(1080), ..Default::default() };
        assert_eq!(recording.output_size(FrameSize::new(3440, 1440)), FrameSize::new(2580, 1080));
        assert_eq!(recording.output_size(QHD), FHD);
        let native = RecordingSettings::default();
        assert_eq!(native.output_size(QHD), QHD);
    }
}
