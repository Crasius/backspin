//! Re-encoding a clip in place: the clip's video encoded again smaller, the result
//! replacing the original file. Unlike an export it is no copy for sharing: the clip stays the
//! same library clip with every sound track, its markers and its input track, so a re-encode
//! touches the video alone, keeps the whole file and burns nothing in.
//!
//! - **What it makes** is a [`Recode`]: a codec, a rate control (a bitrate or constant quality,
//!   as the recording settings name them), the most lines and the most frames a second. Never
//!   more than the clip has: a smaller picture and frame rate only, and a bitrate at most the
//!   clip's own.
//! - **The templates** ([`Template`]) are fixed, no settings section (ours): the clip's game's
//!   current recording settings on top, then three of our own in the codec those settings name,
//!   the one this graphics card records in.
//! - **What it would lose** ([`Lowered`]): a picture or frame rate below the recording's own is
//!   the one loss the user sees; the question before a run names it.
//! - **Nothing to gain** ([`Recode::gains_nothing`]): a clip already in the template's codec
//!   at or below its picture, frame rate and bitrate is left alone.

use super::plan::{finish, picture_of, pixel_rate, rate_of, shape_at, to_bitrate};
use super::{ClipFacts, Plan};
use crate::clip::VideoCodec;
use crate::settings::{OutputResolution, RateControl, RecordingSettings};
use crate::units::{Bitrate, FrameRate};

/// What a re-encode makes of a clip's video (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recode {
    pub codec: VideoCodec,
    /// A bitrate names the rate at the most lines and frames a second; a smaller result gets
    /// the share its pixels a second are of that, as an export preset's bitrate does.
    pub rate: RateControl,
    /// The most lines; `None` keeps the clip's.
    pub lines: Option<u32>,
    /// The most frames a second; `None` keeps the clip's.
    pub fps: Option<u32>,
}

/// A template in the Re-encode menu (module doc), in menu order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Template {
    /// The clip's game's recording settings as they are now.
    Recording,
    /// Up to 1440p at the clip's frame rate, 40 Mbit/s.
    High,
    /// Up to 1080p60, 16 Mbit/s.
    Balanced,
    /// Up to 1080p60, 8 Mbit/s: the Compact export's values.
    Small,
}

/// How a re-encode stays below what a clip was recorded at: the picture, the frame rate or
/// both; `None` on a side that stays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lowered {
    /// The recorded lines and the new ones.
    pub lines: Option<(u32, u32)>,
    /// The recorded frames a second and the new ones, rounded.
    pub fps: Option<(u32, u32)>,
}

impl Recode {
    /// What `recording` records: its codec, rate control, picture and frame rate.
    pub const fn of_recording(recording: &RecordingSettings) -> Self {
        let lines = match recording.resolution {
            OutputResolution::Native => None,
            OutputResolution::Height(lines) => Some(lines),
        };
        Self {
            codec: recording.codec,
            rate: recording.rate_control,
            lines,
            fps: Some(recording.frame_rate),
        }
    }

    /// What this makes of a clip with `facts`. The plan's video bitrate is the target of a
    /// bitrate, and the clip's own for constant quality, whose size is known only once it ran:
    /// the most it may come to before the result is thrown away as not smaller.
    pub fn plan(&self, facts: &ClipFacts) -> Plan {
        let size = picture_of(facts.size, self.lines);
        let fps = rate_of(facts.frame_rate, self.fps);
        let video = match self.rate {
            RateControl::Bitrate(rate) => {
                let top = pixel_rate(
                    shape_at(facts.size, self.lines),
                    self.fps.map_or(facts.frame_rate, FrameRate::fps),
                );
                let shared = (u128::from(rate.as_bps()) * pixel_rate(size, fps))
                    .checked_div(top)
                    .unwrap_or(0);
                to_bitrate(shared).min(facts.bitrate)
            }
            RateControl::Preset(preset) => {
                preset.bitrate(self.codec, size, fps.rounded()).min(facts.bitrate)
            }
            RateControl::Quality(_) => facts.bitrate,
        };
        let sound = Bitrate::from_bps(facts.track_bitrate.as_bps().saturating_mul(facts.tracks));
        finish(size, fps, video, sound, facts.length)
    }

    /// Where this stays below what the clip of `facts` was recorded at.
    pub fn lowered(&self, facts: &ClipFacts) -> Lowered {
        let made = self.plan(facts);
        let (was, now) = (facts.size.height, made.size.height);
        let (was_fps, now_fps) = (facts.frame_rate.rounded(), made.frame_rate.rounded());
        Lowered {
            lines: (now < was).then_some((was, now)),
            fps: (now_fps < was_fps).then_some((was_fps, now_fps)),
        }
    }

    /// Whether a re-encode of the clip of `facts`, recorded in `codec`, can only come out as
    /// large as it is: the same codec, picture and frame rate, and a bitrate not below the
    /// clip's. Constant quality never says so here; its result is weighed after it ran.
    pub fn gains_nothing(&self, codec: VideoCodec, facts: &ClipFacts) -> bool {
        let made = self.plan(facts);
        matches!(self.rate, RateControl::Bitrate(_) | RateControl::Preset(_))
            && codec == self.codec
            && made.size == facts.size
            && made.frame_rate == facts.frame_rate
            && made.video_bitrate >= facts.bitrate
    }

    /// The entry's words: "AV1 · 1440p60 · 40 Mbps", "HEVC · 144 fps · Quality 28".
    pub fn label(&self) -> String {
        format!("{} · {}", self.codec.label(), self.values())
    }

    /// The entry's words without the codec, where each clip keeps its game's: "1440p · 40 Mbps".
    pub fn values(&self) -> String {
        let picture = match (self.lines, self.fps) {
            (Some(lines), Some(fps)) => format!("{lines}p{fps}"),
            (Some(lines), None) => format!("{lines}p"),
            (None, Some(fps)) => format!("{fps} fps"),
            (None, None) => "Source".to_owned(),
        };
        let rate = match self.rate {
            RateControl::Preset(preset) => preset.label().to_owned(),
            RateControl::Bitrate(rate) => rate.to_string(),
            RateControl::Quality(level) => format!("Quality {}", RateControl::score(level)),
        };
        format!("{picture} · {rate}")
    }
}

impl Template {
    pub const ALL: [Self; 4] = [Self::Recording, Self::High, Self::Balanced, Self::Small];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Recording => "Recording settings",
            Self::High => "High",
            Self::Balanced => "Balanced",
            Self::Small => "Small",
        }
    }

    /// What this template makes of a clip whose game records with `recording`.
    pub fn recode(self, recording: &RecordingSettings) -> Recode {
        let ours = |lines, fps, mbps| Recode {
            codec: recording.codec,
            rate: RateControl::Bitrate(Bitrate::from_mbps(mbps)),
            lines: Some(lines),
            fps,
        };
        match self {
            Self::Recording => Recode::of_recording(recording),
            Self::High => ours(1440, None, 40),
            Self::Balanced => ours(1080, Some(60), 16),
            Self::Small => ours(1080, Some(60), 8),
        }
    }
}

impl Lowered {
    pub const fn is_lower(&self) -> bool {
        self.lines.is_some() || self.fps.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::TimeSpan;
    use crate::units::FrameSize;

    fn facts(width: u32, height: u32, fps: u32, mbps: u32) -> ClipFacts {
        ClipFacts {
            size: FrameSize::new(width, height),
            frame_rate: FrameRate::fps(fps),
            bitrate: Bitrate::from_mbps(mbps),
            length: TimeSpan::from_secs(60),
            tracks: 2,
            track_bitrate: Bitrate::from_kbps(192),
        }
    }

    fn recording(
        codec: VideoCodec,
        fps: u32,
        resolution: OutputResolution,
        rate: RateControl,
    ) -> RecordingSettings {
        RecordingSettings {
            codec,
            frame_rate: fps,
            resolution,
            rate_control: rate,
            ..RecordingSettings::default()
        }
    }

    #[test]
    fn the_recording_template_takes_the_games_settings_and_never_goes_above_the_clip() {
        let games = recording(
            VideoCodec::Hevc,
            60,
            OutputResolution::Height(1080),
            RateControl::Bitrate(Bitrate::from_mbps(30)),
        );
        let recode = Template::Recording.recode(&games);
        assert_eq!(recode.lines, Some(1080));
        assert_eq!(recode.fps, Some(60));
        // A 1440p144 clip at 100 Mbit/s: 1080p60 at the settings' 30 Mbit/s.
        let made = recode.plan(&facts(2560, 1440, 144, 100));
        assert_eq!((made.size, made.frame_rate), (FrameSize::new(1920, 1080), FrameRate::fps(60)));
        assert_eq!(made.video_bitrate, Bitrate::from_mbps(30));
        // A 720p30 clip at 6 Mbit/s keeps its picture, its rate and at most its bitrate.
        let made = recode.plan(&facts(1280, 720, 30, 6));
        assert_eq!((made.size, made.frame_rate), (FrameSize::new(1280, 720), FrameRate::fps(30)));
        assert_eq!(made.video_bitrate, Bitrate::from_mbps(6));
    }

    #[test]
    fn a_native_resolution_keeps_the_clips_picture_and_constant_quality_plans_at_its_bitrate() {
        let games =
            recording(VideoCodec::Av1, 144, OutputResolution::Native, RateControl::Quality(24));
        let recode = Template::Recording.recode(&games);
        let clip = facts(3840, 2160, 144, 120);
        let made = recode.plan(&clip);
        assert_eq!(made.size, clip.size);
        assert_eq!(made.video_bitrate, clip.bitrate, "the most it may come to");
        assert!(!recode.lowered(&clip).is_lower());
        assert!(!recode.gains_nothing(VideoCodec::Av1, &clip), "quality is weighed after");
    }

    #[test]
    fn a_bitrate_gets_the_share_of_a_smaller_picture() {
        let recode = Template::High.recode(&RecordingSettings::default());
        // 1080p at the clip's 60 fps of "40 Mbit/s up to 1440p": 22.5 Mbit/s.
        let made = recode.plan(&facts(1920, 1080, 60, 80));
        assert_eq!(made.size, FrameSize::new(1920, 1080));
        assert_eq!(made.video_bitrate, Bitrate::from_kbps(22_500));
    }

    #[test]
    fn lowered_names_the_picture_and_the_frame_rate_below_the_recordings() {
        let small = Template::Small.recode(&RecordingSettings::default());
        let lowered = small.lowered(&facts(2560, 1440, 144, 100));
        assert_eq!(lowered.lines, Some((1440, 1080)));
        assert_eq!(lowered.fps, Some((144, 60)));
        let kept = small.lowered(&facts(1920, 1080, 60, 100));
        assert_eq!(kept, Lowered::default());
        assert!(!kept.is_lower());
    }

    #[test]
    fn a_clip_already_at_or_below_the_template_gains_nothing() {
        let small = Template::Small.recode(&RecordingSettings::default());
        assert!(small.gains_nothing(VideoCodec::Av1, &facts(1920, 1080, 60, 8)));
        assert!(small.gains_nothing(VideoCodec::Av1, &facts(1280, 720, 30, 1)), "smaller yet");
        assert!(!small.gains_nothing(VideoCodec::H264, &facts(1280, 720, 30, 2)), "another codec");
        assert!(!small.gains_nothing(VideoCodec::Av1, &facts(1920, 1080, 60, 20)));
    }

    #[test]
    fn labels_name_codec_picture_and_rate() {
        let small = Template::Small.recode(&RecordingSettings::default());
        assert_eq!(small.label(), "AV1 · 1080p60 · 8\u{a0}Mbps");
        assert_eq!(small.values(), "1080p60 · 8\u{a0}Mbps");
        let games =
            recording(VideoCodec::Hevc, 144, OutputResolution::Native, RateControl::Quality(24));
        assert_eq!(Template::Recording.recode(&games).label(), "HEVC · 144 fps · Quality 28");
    }
}
