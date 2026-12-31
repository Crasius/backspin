//! The recording settings' own arithmetic: the ranges its values are clamped into, the quality
//! presets, and what a replay buffer and an hour of play cost in bytes, the
//! numbers the engine's ring runs on (`bsp-engine`, `config`, Ring budget) and the settings page
//! names. Every number here is our own.
//!
//! - **Presets** ([`RatePreset`]): a preset is stored as itself ([`RateControl::Preset`]) and
//!   becomes a constant bitrate where the picture is known: the encoder resolves it for the size it
//!   opens and its frame rate (`bsp-encode`, `EncoderConfig::rate_plan`). They are meant for
//!   clips people share and keep, not for mastering: Balanced lies where `YouTube` asks for uploads
//!   (12 Mbit/s of H.264 at 1080p60, 24 at 1440p60) and Medal for clips (10 to 15 of HEVC at 1080p,
//!   15 to 25 at 1440p), Small under it for many clips on little space, High where fast games no
//!   longer show the encoder. Who wants more sets a bitrate of their own.
//!   The bitrate at 2560 x 1440 and 60 fps scales with the pixels and the frame rate, each to the
//!   power 0.7 that kept the same VMAF on 1080p and on 60 fps (measured; 2160p and above 120 fps
//!   extrapolate). H.264 needs about a third more than AV1 and HEVC for the same picture. In
//!   Mbit/s of AV1 or HEVC, Small / Balanced / High:
//!
//!   | | 30 fps | 60 fps | 120 fps |
//!   |---|---|---|---|
//!   | 720p | 5 / 5 / 8 | 5 / 8 / 13 | 7 / 12 / 22 |
//!   | 1080p | 5 / 8 / 14 | 8 / 13 / 23 | 13 / 22 / 38 |
//!   | 1440p | 7 / 12 / 22 | 12 / 20 / 35 | 19 / 32 / 57 |
//!   | 2160p | 13 / 22 / 38 | 21 / 35 / 62 | 34 / 57 / 100 |
//! - **Budgets** plan the most a setting may take before the picture is known
//!   ([`RecordingSettings::planned_bitrate`]): a preset at [`RecordingSettings::PLANNED_NATIVE`]
//!   for "Same as the game" and as wide as [`RecordingSettings::WIDEST`] for a chosen height,
//!   constant quality at its maximum. The ring takes blocks as packets
//!   come and holds the buffer length, so a budget above the real rate costs no RAM.
//! - **An hour of play** ([`RecordingSettings::expected_bitrate`]) names what a setting is
//!   expected to take on a known picture: a preset resolved for it, and constant quality by its
//!   level from the rates measured on both clips, at most its maximum. Constant quality's size
//!   follows the picture's detail as well, so that number is an estimate.

use bsp_i18n::t;
use serde::{Deserialize, Serialize};

use super::{AudioSettings, OutputResolution, RateControl, RecordingSettings};
use crate::clip::VideoCodec;
use crate::time::TimeSpan;
use crate::units::{Bitrate, ByteSize, FrameSize};

/// The picture the presets are named for and constant quality's rates were measured on (module doc),
/// each at its own frame rate.
const REFERENCE_PIXELS: f64 = 2560.0 * 1440.0;
const PRESET_FPS: f64 = 60.0;
const QUALITY_FPS: f64 = 120.0;
/// How a preset's rate follows the pixels and the frame rate: the powers that kept VMAF's 5th
/// percentile on both clips (module doc).
const SIZE_POWER: f64 = 0.7;
const FPS_POWER: f64 = 0.7;
/// How constant quality's rate follows them: the powers of the measured rates.
const QUALITY_SIZE_POWER: f64 = 0.95;
const QUALITY_FPS_POWER: f64 = 0.8;
/// The bitrate range a preset resolves into, as the bitrate slider's.
const PRESET_MBPS: (f64, f64) = (5.0, 400.0);

/// The rate factor of `size` at `fps` against the reference picture at `reference_fps`, with the
/// powers `size_power` and `fps_power` (module doc, Presets).
fn picture_factor(
    size: FrameSize,
    (fps, reference_fps): (u32, f64),
    (size_power, fps_power): (f64, f64),
) -> f64 {
    let pixels = f64::from(size.width) * f64::from(size.height);
    (pixels / REFERENCE_PIXELS).powf(size_power)
        * (f64::from(fps.max(1)) / reference_fps).powf(fps_power)
}

/// A named quality: a bitrate per codec at the reference picture (module doc, Presets).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RatePreset {
    /// Many clips on little space, and for sending.
    Small,
    /// The default: what a shared clip needs.
    Balanced,
    /// For fast games and for cutting later.
    High,
}

impl RatePreset {
    pub const ALL: [Self; 3] = [Self::Small, Self::Balanced, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => t!("rate.small"),
            Self::Balanced => t!("rate.balanced"),
            Self::High => t!("rate.high"),
        }
    }

    /// The bitrate at the reference picture for `codec`, in Mbit/s.
    const fn reference_mbps(self, codec: VideoCodec) -> u32 {
        match (self, codec) {
            (Self::Small, VideoCodec::Av1 | VideoCodec::Hevc) => 12,
            (Self::Small, VideoCodec::H264) => 16,
            (Self::Balanced, VideoCodec::Av1 | VideoCodec::Hevc) => 20,
            (Self::Balanced, VideoCodec::H264) => 27,
            (Self::High, VideoCodec::Av1 | VideoCodec::Hevc) => 35,
            (Self::High, VideoCodec::H264) => 47,
        }
    }

    /// The constant bitrate of this preset for `codec` on a picture of `size` at `fps`, in whole
    /// Mbit/s.
    pub fn bitrate(self, codec: VideoCodec, size: FrameSize, fps: u32) -> Bitrate {
        let factor = picture_factor(size, (fps, PRESET_FPS), (SIZE_POWER, FPS_POWER));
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

    /// The level constant quality starts at in `codec`: about Balanced's size on the reference
    /// picture, by the measured rates.
    pub const fn usual_level(codec: VideoCodec) -> u8 {
        match codec {
            VideoCodec::Av1 => 38,
            VideoCodec::Hevc => 31,
            VideoCodec::H264 => 29,
        }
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
    /// The widest screen a chosen height is planned for: 32 to 9 makes twice the pixels of 16 to 9.
    pub const WIDEST: FrameSize = FrameSize::new(5120, 1440);
    /// The smallest picture a running preset is taken to have where nobody knows it
    /// ([`Self::least_bitrate`]): a chosen height only scales down, so a small game stays small.
    const SMALLEST: FrameSize = FrameSize::new(960, 720);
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
                let native = match self.resolution {
                    OutputResolution::Native => Self::PLANNED_NATIVE,
                    OutputResolution::Height(_) => Self::WIDEST,
                };
                preset.bitrate(self.codec, self.output_size(native), self.frame_rate)
            }
            RateControl::Bitrate(rate) => rate,
            RateControl::Quality(_) => Self::QUALITY_CEILING,
        }
    }

    /// The least this may record at on a picture nobody named: what another bitrate has to stay
    /// under to be no raise for sure.
    pub fn least_bitrate(&self) -> Bitrate {
        match self.rate_control {
            RateControl::Preset(preset) => {
                preset.bitrate(self.codec, Self::SMALLEST, self.frame_rate)
            }
            _ => self.planned_bitrate(),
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
                        (self.frame_rate, QUALITY_FPS),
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

        settings.audio.system = true;
        settings.audio.microphone = true;
        let three = settings.recording.buffer_bytes(&settings.audio, TimeSpan::from_secs(60));
        assert_eq!(three, ByteSize::from_bytes(754_500_000), "three audio tracks");
    }

    /// Regression: the presets were one bitrate whatever the picture, so 1080p at 60 fps
    /// recorded as many bytes as 1440p at 120.
    #[test]
    fn a_preset_follows_the_pictures_size_and_frame_rate() {
        let hevc = |size, fps| {
            RatePreset::ALL.map(|p| p.bitrate(VideoCodec::Hevc, size, fps).as_bps() / 1_000_000)
        };
        assert_eq!(hevc(FHD, 60), [8, 13, 23], "the module doc's table");
        assert_eq!(hevc(QHD, 60), [12, 20, 35]);
        assert_eq!(hevc(QHD, 120), [19, 32, 57]);
        assert_eq!(hevc(UHD, 60), [21, 35, 62]);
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
                    let rates = RatePreset::ALL.map(|p| p.bitrate(codec, size, fps));
                    assert!(rates.is_sorted_by(|a, b| a < b), "{codec:?} {size} {fps}");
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
        let widest = FrameSize::new(3840, 1080);
        let at_1080 = RatePreset::Balanced.bitrate(VideoCodec::Av1, widest, fps);
        assert_eq!(recording.planned_bitrate(), at_1080, "a chosen height on a 32:9 screen");
        assert_eq!(recording.expected_bitrate(FrameSize::new(5120, 1440)), at_1080);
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
    fn constant_quality_starts_at_about_balanced() {
        for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
            let rate_control = RateControl::Quality(RateControl::usual_level(codec));
            let recording =
                RecordingSettings { codec, frame_rate: 60, rate_control, ..Default::default() };
            let wanted = RatePreset::Balanced.bitrate(codec, QHD, 60).as_bps();
            let rate = recording.expected_bitrate(QHD).as_bps();
            assert!(rate.abs_diff(wanted) <= 2_000_000, "{codec:?}: {rate} for {wanted}");
        }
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
