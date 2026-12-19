//! The track model shared by the writers, the reader, trim and decode.
//!
//! A track is one video stream (AV1, HEVC or H.264) or one AAC audio stream ([`TrackSpec`]); its samples
//! ([`Sample`]) carry timestamps in the track's own time base, `1/timescale`:
//! - video: a multiple of the frame rate near 90 kHz (`num * ceil(90000 / num)`), so every frame
//!   lasts a whole number of ticks: 144 fps and 60 fps land on 90 000 exactly, 165 fps on 90 090,
//!   59.94 fps on 120 000. A plain 1/90000 base would give 165 fps frames of 545.45 ticks.
//! - audio: the sample rate (48 kHz), so an AAC frame lasts exactly 1024 ticks.
//!
//! QPC time ([`bsp_model::time`]) becomes track ticks only here, at the mux boundary (PL-04):
//! [`TrackSpec::ticks_between`]. All tracks of one file share an origin, so a pts compares across
//! tracks after rescaling ([`MediaTime`]).
//!
//! Audio `priming` is the encoder delay in samples at the start of the track's sample list: the
//! decoded output's first `priming` samples are not content and the edit list hides them. A
//! sample's `pts` is the time of its first decoded sample, priming included, so a producer that
//! knows the capture time `A` of its first input sample stamps the first packet `A - priming`.

use std::cmp::Ordering;

use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, TimeBase};

use crate::codec::aac::AacConfig;
use crate::codec::{VideoConfig, av1};
use crate::error::{MediaError, Result};

/// The video base aims near 90 kHz, the MPEG convention, so sub-frame edit offsets stay fine.
const VIDEO_TICKS_PER_SEC: u32 = 90_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrackSpec {
    Video(VideoSpec),
    Audio(AudioSpec),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoSpec {
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    /// Ticks per second: the frame-rate multiple of the module doc for files this crate
    /// writes, the file's `mdhd` value for files it reads.
    pub timescale: u32,
    pub config: VideoConfig,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioSpec {
    pub kind: AudioTrackKind,
    /// The `AudioSpecificConfig` bytes for `esds`.
    pub asc: Vec<u8>,
    pub config: AacConfig,
    /// Encoder delay in samples at the start of the sample list (module doc).
    pub priming: u32,
}

/// One encoded access unit: a video frame as its track's MP4 sample
/// ([`crate::codec::sample_of`]; the writers take AV1 with its temporal delimiters too) or a raw AAC
/// frame. `data` borrows the producer's buffer (the replay ring's packet); nothing is copied
/// until it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample<'a> {
    pub data: &'a [u8],
    /// Presentation time in track ticks; equal to the decode time, as there are no B-frames.
    pub pts: i64,
    /// Ticks until the next sample. Writers take the gap to the next sample's pts where there is
    /// one and use this only for a track's last sample.
    pub duration: u32,
    pub keyframe: bool,
}

/// A point in time as `value / timescale` seconds, exact across time bases.
#[derive(Clone, Copy, Debug)]
pub struct MediaTime {
    pub value: i64,
    pub timescale: u32,
}

impl VideoSpec {
    /// The spec from what the encoder hands out for `codec`: the AV1 sequence header OBU, or
    /// the parameter sets of HEVC or H.264 as an Annex B byte stream. The sample entry's record
    /// and the picture size come from it.
    pub fn from_encoder(codec: VideoCodec, header: &[u8], frame_rate: FrameRate) -> Result<Self> {
        if frame_rate.num == 0 || frame_rate.den == 0 {
            return Err(MediaError::InvalidInput("frame rate"));
        }
        let config = VideoConfig::from_encoder(codec, header)?;
        let info = config.info();
        let factor = VIDEO_TICKS_PER_SEC.div_ceil(frame_rate.num);
        let timescale =
            frame_rate.num.checked_mul(factor).ok_or(MediaError::InvalidInput("frame rate"))?;
        Ok(Self { width: info.width, height: info.height, frame_rate, timescale, config })
    }

    /// One frame in track ticks, rounded to the nearest tick (exact for the writer's bases).
    pub fn frame_duration(&self) -> u32 {
        let num = i64::from(self.frame_rate.den);
        let ticks = rescale(num, self.frame_rate.num, self.timescale, Rounding::Nearest);
        u32::try_from(ticks).unwrap_or(u32::MAX).max(1)
    }
}

impl AudioSpec {
    pub fn new(kind: AudioTrackKind, asc: &[u8], priming: u32) -> Result<Self> {
        let config = AacConfig::parse(asc)?;
        Ok(Self { kind, asc: asc.to_vec(), config, priming })
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    pub fn channels(&self) -> u8 {
        self.config.channels
    }
}

impl TrackSpec {
    pub fn timescale(&self) -> u32 {
        match self {
            Self::Video(v) => v.timescale.max(1),
            Self::Audio(a) => a.sample_rate().max(1),
        }
    }

    pub fn time_base(&self) -> TimeBase {
        TimeBase::new(1, self.timescale())
    }

    pub fn is_video(&self) -> bool {
        matches!(self, Self::Video(_))
    }

    /// A sample of this track as the file stores it: AV1 without the temporal delimiters a
    /// producer may have left at its start (the AV1 binding, 2.4), everything else as it is.
    pub(crate) fn stored<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        match self {
            Self::Video(VideoSpec { config: VideoConfig::Av1(_), .. }) => {
                av1::strip_temporal_delimiters(data)
            }
            Self::Video(_) | Self::Audio(_) => data,
        }
    }

    /// The QPC span from `origin` to `at` in track ticks, rounded to the nearest tick.
    pub fn ticks_between(&self, origin: Timestamp, at: Timestamp) -> Result<i64> {
        self.ticks(at.since(origin))
    }

    /// A span in track ticks, rounded to the nearest tick.
    pub fn ticks(&self, span: TimeSpan) -> Result<i64> {
        self.time_base().ticks_of(span).ok_or(MediaError::InvalidInput("time out of range"))
    }

    /// Track ticks as a span, rounded to the nearest 100 ns.
    pub fn span(&self, ticks: i64) -> TimeSpan {
        MediaTime::new(ticks, self.timescale()).as_span()
    }

    pub fn as_video(&self) -> Option<&VideoSpec> {
        match self {
            Self::Video(v) => Some(v),
            Self::Audio(_) => None,
        }
    }

    pub fn as_audio(&self) -> Option<&AudioSpec> {
        match self {
            Self::Audio(a) => Some(a),
            Self::Video(_) => None,
        }
    }
}

impl MediaTime {
    pub const fn new(value: i64, timescale: u32) -> Self {
        Self { value, timescale }
    }

    pub fn from_span(span: TimeSpan, timescale: u32) -> Self {
        let value = TimeBase::new(1, timescale).ticks_of(span).unwrap_or(i64::MAX);
        Self { value, timescale }
    }

    /// The time in ticks of `timescale`, rounded to the nearest tick (halves away from zero).
    pub fn rescale(self, timescale: u32) -> i64 {
        rescale(self.value, self.timescale, timescale, Rounding::Nearest)
    }

    /// The time in ticks of `timescale`, rounded down.
    pub fn rescale_floor(self, timescale: u32) -> i64 {
        rescale(self.value, self.timescale, timescale, Rounding::Floor)
    }

    /// The time in ticks of `timescale`, rounded up.
    pub fn rescale_ceil(self, timescale: u32) -> i64 {
        rescale(self.value, self.timescale, timescale, Rounding::Ceil)
    }

    pub fn as_span(self) -> TimeSpan {
        TimeSpan::from_hns(rescale(self.value, self.timescale, 10_000_000, Rounding::Nearest))
    }
}

impl PartialEq for MediaTime {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for MediaTime {}

impl PartialOrd for MediaTime {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for MediaTime {
    fn cmp(&self, other: &Self) -> Ordering {
        let a = i128::from(self.value) * i128::from(other.timescale.max(1));
        let b = i128::from(other.value) * i128::from(self.timescale.max(1));
        a.cmp(&b)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Rounding {
    Nearest,
    Floor,
    Ceil,
}

/// `value * to / from` with the chosen rounding, saturating at the `i64` range. A zero
/// timescale counts as one, so hostile headers cannot divide by zero.
pub(crate) fn rescale(value: i64, from: u32, to: u32, rounding: Rounding) -> i64 {
    let num = i128::from(value) * i128::from(to.max(1));
    let den = i128::from(from.max(1));
    let out = match rounding {
        Rounding::Floor => num.div_euclid(den),
        Rounding::Ceil => -(-num).div_euclid(den),
        Rounding::Nearest if num >= 0 => (num + den / 2) / den,
        Rounding::Nearest => -((-num + den / 2) / den),
    };
    i64::try_from(out).unwrap_or(if out < 0 { i64::MIN } else { i64::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_timescale_gives_whole_ticks_per_frame() {
        let cases = [
            (144, 1, 90_000, 625),
            (60, 1, 90_000, 1500),
            (165, 1, 90_090, 546),
            (240, 1, 90_000, 375),
        ];
        for (num, den, timescale, frame) in cases {
            let factor = VIDEO_TICKS_PER_SEC.div_ceil(num);
            assert_eq!((num * factor, den * factor), (timescale, frame), "{num}/{den}");
        }
        let ntsc = VIDEO_TICKS_PER_SEC.div_ceil(60_000);
        assert_eq!((60_000 * ntsc, 1001 * ntsc), (120_000, 2002));
    }

    #[test]
    fn rescale_rounds_as_asked_and_media_times_compare_exactly() {
        assert_eq!(rescale(1, 48_000, 90_000, Rounding::Nearest), 2); // 1.875
        assert_eq!(rescale(1, 48_000, 90_000, Rounding::Floor), 1);
        assert_eq!(rescale(-1, 48_000, 90_000, Rounding::Floor), -2);
        assert_eq!(rescale(-1, 48_000, 90_000, Rounding::Ceil), -1);
        assert_eq!(rescale(-1, 48_000, 90_000, Rounding::Nearest), -2);
        assert_eq!(rescale(i64::MAX, 1, 90_000, Rounding::Nearest), i64::MAX);
        assert_eq!(rescale(5, 0, 1, Rounding::Nearest), 5);
        assert_eq!(MediaTime::new(625, 90_000), MediaTime::new(1, 144));
        assert_eq!(MediaTime::new(1024, 48_000), MediaTime::new(1920, 90_000));
        assert!(MediaTime::new(1024, 48_000) > MediaTime::new(1919, 90_000));
        assert_eq!(MediaTime::new(90_000, 90_000).as_span(), TimeSpan::from_secs(1));
    }
}
