//! The Quality row: the two presets of `bsp_model::settings::RatePreset`, a bitrate of the user's
//! own and constant quality, and what an hour of play takes with them.
//!
//! - **One stored value.** A pick writes the rate control alone: a preset as itself, "Custom
//!   bitrate" and "Constant quality" as the user's last own bitrate and level.
//! - **The picture.** A preset's bitrate and constant quality's size follow the recorded
//!   picture, so their numbers are for the game's picture as the page knows it: the size of the
//!   monitor the settings window is on for "Same as the game" (`SettingsPage::screen`), scaled
//!   to a chosen height, at the settings' frame rate.
//! - **An hour of play** is the video and every audio track turned on, in decimal GB as a
//!   bitrate counts (`RecordingSettings::expected_bitrate`). The hint names the number alone:
//!   the resolution and frame rate rows above it already say the picture it is for. Constant
//!   quality's size follows the picture's detail as well: NVENC's is the measured mean, named
//!   like a preset's. Its maximum (`RecordingSettings::QUALITY_CEILING`) is the encoder's cap,
//!   not a size anyone records, so the row does not name it. AMF and oneVPL hold a fixed
//!   quantizer with no number measured.

use bsp_model::control::EncoderBackend;
use bsp_model::settings::{RateControl, RatePreset, RecordingSettings, Settings};
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize, FrameSize};

/// One entry of the Quality row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Preset(RatePreset),
    /// A constant bitrate of the user's own.
    Bitrate,
    /// Constant quality at a level.
    Level,
}

/// The row's entries in their order.
pub const QUALITIES: [Quality; 4] = [
    Quality::Preset(RatePreset::Balanced),
    Quality::Preset(RatePreset::NearLossless),
    Quality::Bitrate,
    Quality::Level,
];

impl Quality {
    /// The entry `recording` stands for.
    pub const fn of(recording: &RecordingSettings) -> Self {
        match recording.rate_control {
            RateControl::Preset(preset) => Self::Preset(preset),
            RateControl::Bitrate(_) => Self::Bitrate,
            RateControl::Quality(_) => Self::Level,
        }
    }

    pub const fn words(self) -> &'static str {
        match self {
            Self::Preset(preset) => preset.label(),
            Self::Bitrate => "Custom bitrate",
            Self::Level => "Constant quality",
        }
    }

    /// The rate control this entry makes, from the user's last own bitrate and level (module doc,
    /// One stored value).
    pub const fn rate(self, own_bitrate: Bitrate, own_level: u8) -> RateControl {
        match self {
            Self::Preset(preset) => RateControl::Preset(preset),
            Self::Bitrate => RateControl::Bitrate(own_bitrate),
            Self::Level => RateControl::Quality(own_level),
        }
    }
}

/// What an hour of play takes (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hour {
    /// A bitrate, a preset or constant quality on NVENC: about this many decimal GB.
    About(u64),
    /// Constant quality on AMF or oneVPL: no number holds.
    FollowsPicture,
}

impl Hour {
    /// The hour of `settings` on `backend` when the game's picture is `native` (`None` while no
    /// recorder named the GPU: NVENC's numbers, the ones measured).
    pub fn of(settings: &Settings, backend: Option<EncoderBackend>, native: FrameSize) -> Self {
        let recording = &settings.recording;
        let gb = |video| gb(RecordingSettings::bytes_over(video, &settings.audio, HOUR));
        match (recording.rate_control, backend) {
            (RateControl::Quality(_), Some(backend)) if backend != EncoderBackend::Nvenc => {
                Self::FollowsPicture
            }
            _ => Self::About(gb(recording.expected_bitrate(native))),
        }
    }

    /// The short words of the quick settings' row: "About 27 GB".
    pub fn short(&self) -> String {
        match self {
            Self::About(gb) => format!("About {gb} GB"),
            Self::FollowsPicture => "Follows the picture".to_owned(),
        }
    }

    /// The rate row's hint: "About 27 GB per hour."
    pub fn sentence(&self) -> String {
        match self {
            Self::About(gb) => format!("About {gb} GB per hour."),
            Self::FollowsPicture => "Size per hour follows the picture.".to_owned(),
        }
    }
}

const HOUR: TimeSpan = TimeSpan::from_secs(3600);

/// `bytes` in whole decimal GB, rounded.
const fn gb(bytes: ByteSize) -> u64 {
    bytes.as_bytes().saturating_add(500_000_000) / 1_000_000_000
}

/// A preset's bitrate on the picture of `native` in words: "52 Mbps" (module doc, The
/// picture).
pub fn preset_rate(recording: &RecordingSettings, native: FrameSize) -> String {
    recording.expected_bitrate(native).to_string()
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::VideoCodec;
    use bsp_model::settings::OutputResolution;

    use super::*;

    const QHD: FrameSize = FrameSize::new(2560, 1440);

    #[test]
    fn a_pick_writes_the_rate_and_reads_back_as_its_entry() {
        let mut recording = RecordingSettings::default();
        assert_eq!(Quality::of(&recording), Quality::Preset(RatePreset::Balanced));
        for entry in QUALITIES {
            recording.rate_control = entry.rate(Bitrate::from_mbps(45), 24);
            assert_eq!(Quality::of(&recording), entry, "{entry:?}");
        }
        assert_eq!(recording.rate_control, RateControl::Quality(24));
        // A codec change keeps the preset: it is stored as itself.
        recording.rate_control =
            Quality::Preset(RatePreset::NearLossless).rate(Bitrate::from_mbps(45), 1);
        recording.codec = VideoCodec::H264;
        assert_eq!(Quality::of(&recording), Quality::Preset(RatePreset::NearLossless));
    }

    fn quiet() -> Settings {
        let mut settings = Settings::default();
        (settings.audio.system, settings.audio.microphone) = (false, false);
        settings.audio.bitrate = Bitrate::from_kbps(160);
        settings.recording.frame_rate = 120;
        settings
    }

    #[test]
    fn an_hour_counts_video_and_every_track() {
        let mut settings = quiet();
        // 60 Mbit/s and 160 kbit/s over an hour: 27 GB and 72 MB.
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(60));
        let hour = Hour::of(&settings, Some(EncoderBackend::Nvenc), QHD);
        assert_eq!(hour, Hour::About(27));
        assert_eq!(hour.sentence(), "About 27 GB per hour.");
        // Balanced is 60 Mbit/s on the reference picture.
        settings.recording.rate_control = RateControl::Preset(RatePreset::Balanced);
        let hour = Hour::of(&settings, None, QHD);
        assert_eq!(hour.sentence(), "About 27 GB per hour.", "the rows above name the picture");
        let amf = Hour::of(&quality(&settings, 20), Some(EncoderBackend::Amf), QHD);
        assert_eq!(amf, Hour::FollowsPicture);
    }

    fn quality(settings: &Settings, level: u8) -> Settings {
        let mut settings = settings.clone();
        settings.recording.rate_control = RateControl::Quality(level);
        settings
    }

    /// Regression: a preset's hour was the same on every picture, and constant quality's the
    /// same on every level.
    #[test]
    fn an_hour_follows_the_picture_and_the_quality_level() {
        let mut settings = quiet();
        settings.recording.rate_control = RateControl::Preset(RatePreset::Balanced);
        let at = |settings: &Settings, native| Hour::of(settings, None, native).short();
        let qhd = at(&settings, QHD);
        assert_ne!(qhd, at(&settings, FrameSize::new(1920, 1080)), "the monitor's size");
        settings.recording.resolution = OutputResolution::Height(1080);
        assert_ne!(qhd, at(&settings, QHD), "a chosen height");
        settings.recording.resolution = OutputResolution::Native;
        settings.recording.frame_rate = 60;
        assert_ne!(qhd, at(&settings, QHD), "the frame rate");

        let hours: Vec<_> = [10, 22, 34].map(|level| at(&quality(&settings, level), QHD)).into();
        assert!(hours[0] != hours[1] && hours[1] != hours[2], "{hours:?}");
        let hour = Hour::of(&quality(&settings, 1), None, QHD);
        assert_eq!(hour, Hour::About(90), "level 1 is at the maximum");
        // Regression: the hint named the encoder's cap ("up to 90 GB") beside the mean.
        let mean = Hour::of(&quality(&settings, 28), None, QHD).sentence();
        assert!(mean.starts_with("About ") && mean.ends_with(" GB per hour."), "{mean}");
        // A bitrate of the user's own is the same on every picture.
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(60));
        assert_eq!(at(&settings, QHD), at(&settings, FrameSize::new(3840, 2160)));
    }
}
