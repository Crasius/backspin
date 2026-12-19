//! What the player tells its caller: the playback state, why a clip failed, the clip's shape and
//! its audio tracks.

use std::io;
use std::sync::Arc;

use bsp_decode::{Backend, DecodeError};
use bsp_media::MediaError;
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;

use crate::seek::VideoIndex;

/// Where the player stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerState {
    /// No clip is open.
    Empty,
    /// The decode thread opens the clip and decodes its first frame.
    Loading,
    /// Paused on a frame.
    Ready,
    Playing,
    /// Paused at the end; play starts again from the beginning.
    Ended,
    Failed(FailReason),
}

/// Why a clip does not play, in the words the user reads (UW-03).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailReason {
    /// The file is gone.
    Missing,
    /// Another program holds the file without sharing it, or Windows denies access.
    Locked,
    /// Windows reported another error reading the file.
    Unreadable,
    /// The file ends early or contradicts its own format beyond what the reader recovers.
    Damaged,
    /// Valid media this player does not play (another codec, a monochrome video).
    Unsupported,
    /// The file has no video track.
    NoVideo,
    /// The sound's decoder refused the stream.
    Decoder,
    /// The graphics card's decoder does not decode the video, or failed: the clip plays on the GPU
    /// or not at all. Its sentence names what the card lacks.
    Video(DecodeError),
}

/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`: another process holds the file.
const SHARING_ERRORS: [i32; 2] = [32, 33];

impl FailReason {
    pub fn of(error: &MediaError) -> Self {
        match error {
            MediaError::Io { source, .. } => Self::of_io(source),
            MediaError::Truncated(_)
            | MediaError::Malformed(_)
            | MediaError::TooLarge(_)
            | MediaError::InvalidInput(_) => Self::Damaged,
            MediaError::Unsupported(_) => Self::Unsupported,
            MediaError::NoVideo => Self::NoVideo,
            MediaError::VideoDecoder { .. } | MediaError::AudioDecoder(_) => Self::Decoder,
        }
    }

    fn of_io(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::PermissionDenied => Self::Locked,
            io::ErrorKind::UnexpectedEof => Self::Damaged,
            _ if error.raw_os_error().is_some_and(|code| SHARING_ERRORS.contains(&code)) => {
                Self::Locked
            }
            _ => Self::Unreadable,
        }
    }

    /// The sentence the UI shows: the real reason and what helps.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Missing => "The clip file is missing. Move it back into its folder to play it.",
            Self::Locked => "Another program has the clip file open. Close it and try again.",
            Self::Unreadable => {
                "Windows could not read the clip file. Check the drive and try again."
            }
            Self::Damaged => "The clip file is damaged and cannot be played.",
            Self::Unsupported => "This clip uses a video format Backspin cannot play.",
            Self::NoVideo => "The clip file has no video.",
            Self::Decoder => "The sound in this clip could not be decoded.",
            Self::Video(error) => error.sentence(),
        }
    }
}

/// Where the clip's time lies in its file: which share of the clip's length has played when a
/// share of the file's bytes has been read front to back.
///
/// A clip's bytes are not spread evenly over its time: a quiet minute is a tenth the bytes of a
/// loud one, and the index stands before the first frame. A timeline that draws "these bytes are
/// there" by their share of the file therefore draws them beside the moment they play at (the
/// buffered band ran ahead of the playhead with a gap). The points are the video's keyframes, one
/// per keyframe: 8 bytes each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ByteTimes {
    /// A keyframe's share of the file's bytes and of the clip's length, in file order.
    points: Arc<[(f32, f32)]>,
}

impl ByteTimes {
    /// From each keyframe's offset in a file of `len` bytes and its time in a clip `duration`
    /// long, in file order.
    pub fn new(
        keyframes: impl Iterator<Item = (u64, TimeSpan)>,
        len: u64,
        duration: TimeSpan,
    ) -> Self {
        #[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1 for a timeline")]
        let share = |part: f64, whole: f64| ((part / whole.max(1.0)) as f32).clamp(0.0, 1.0);
        #[expect(clippy::cast_precision_loss, reason = "a share from 0 to 1 for a timeline")]
        let (len, length) = (len as f64, duration.as_hns() as f64);
        #[expect(clippy::cast_precision_loss, reason = "a share from 0 to 1 for a timeline")]
        let points = keyframes
            .map(|(offset, at)| (share(offset as f64, len), share(at.as_hns() as f64, length)))
            .collect();
        Self { points }
    }

    /// The share of the clip's length that lies before the file's byte share `bytes`: straight
    /// between two keyframes, the clip's start before the first (the index lies there) and its
    /// end at the file's. A clip without points keeps the share.
    pub fn time_share(&self, bytes: f32) -> f32 {
        let after = self.points.partition_point(|(at, _)| *at <= bytes);
        let Some(&(from, start)) = after.checked_sub(1).and_then(|at| self.points.get(at)) else {
            return if self.points.is_empty() { bytes } else { 0.0 };
        };
        let (to, end) = self.points.get(after).copied().unwrap_or((1.0, 1.0));
        if to <= from {
            return start;
        }
        (start + (end - start) * ((bytes - from) / (to - from))).clamp(0.0, 1.0)
    }

    /// The shares of the file's bytes that hold every picture of the clip's time shares `from`
    /// to `to`: from the keyframe the picture at `from` decodes from, to the first keyframe
    /// after `to`, or the file's end when none follows. Whoever plays a clip read from far
    /// away knows by it whether a stretch plays without a fetch: [`ByteTimes::time_share`]
    /// draws a band and runs straight through a group of pictures, so it names a moment
    /// inside one as there when its keyframe is not. A clip without points keeps the shares.
    pub fn bytes_of(&self, from: f32, to: f32) -> (f32, f32) {
        if self.points.is_empty() {
            return (from, to);
        }
        let first = self.points.partition_point(|(_, at)| *at <= from).saturating_sub(1);
        let next = self.points.partition_point(|(_, at)| *at <= to);
        let byte = |point: usize| self.points.get(point).map(|(byte, _)| *byte);
        (byte(first).unwrap_or(0.0), byte(next).unwrap_or(1.0))
    }
}

/// The open clip's shape.
#[derive(Debug)]
pub struct ClipInfo {
    /// The longest track's presented length.
    pub duration: TimeSpan,
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    /// A recording that ended without its index: it plays to its last complete fragment.
    pub truncated: bool,
    /// Whose decoder its video decodes on.
    pub backend: Backend,
    /// The audio tracks in file order.
    pub tracks: Vec<TrackInfo>,
    /// Where its time lies in its file's bytes.
    pub byte_times: ByteTimes,
    pub(crate) index: Arc<VideoIndex>,
}

#[cfg(test)]
mod byte_time_tests {
    use super::*;

    /// A clip of ten seconds with a keyframe each second: five quiet seconds of 100 bytes
    /// each, then five loud ones of 900 each, behind an index of 500 bytes.
    #[test]
    fn held_bytes_stand_at_the_moment_they_play_at_in_a_clip_of_uneven_rate() {
        let sizes = [100_u64, 100, 100, 100, 100, 900, 900, 900, 900, 900];
        let mut offset = 500;
        let keyframes: Vec<(u64, TimeSpan)> = (0_i64..)
            .zip(sizes)
            .map(|(second, size)| {
                let at = (offset, TimeSpan::from_secs(second));
                offset += size;
                at
            })
            .collect();
        let len = offset;
        let times = ByteTimes::new(keyframes.iter().copied(), len, TimeSpan::from_secs(10));
        #[expect(clippy::cast_precision_loss, reason = "a few thousand bytes")]
        let share = |bytes: u64| bytes as f32 / len as f32;
        let near = |got: f32, want: f32| (got - want).abs() < 1e-4;
        // The playhead at 5 s: exactly the bytes before that keyframe are held, a fifth of
        // the file, and the band's edge stands at the playhead, half the clip.
        let held = share(500 + 500);
        assert!(near(held, 0.181_818), "{held}");
        assert!(near(times.time_share(held), 0.5), "{}", times.time_share(held));
        assert!(near(times.time_share(share(500)), 0.0), "the index is no time");
        assert!(near(times.time_share(share(250)), 0.0));
        assert!(near(times.time_share(share(550)), 0.05), "half the first second");
        assert!(near(times.time_share(share(1000 + 450)), 0.55), "half the sixth");
        assert!(near(times.time_share(1.0), 1.0), "the file's end is the clip's");
        assert!(near(ByteTimes::default().time_share(0.3), 0.3), "no points: the share");
        // The pictures from 4.5 s to 5.2 s: from the keyframe of the fifth second to the
        // keyframe of the seventh, whatever lies between them.
        let (from, to) = times.bytes_of(0.45, 0.52);
        assert!(near(from, share(500 + 400)) && near(to, share(1000 + 900)), "{from} {to}");
        let (from, to) = times.bytes_of(0.5, 0.5);
        assert!(near(from, share(1000)) && near(to, share(1900)), "one picture: its group");
        let (from, to) = times.bytes_of(0.0, 1.0);
        assert!(near(from, share(500)) && near(to, 1.0), "the clip whole: to the file's end");
        assert_eq!(ByteTimes::default().bytes_of(0.2, 0.3), (0.2, 0.3), "no points: the shares");
    }
}

/// One audio track of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackInfo {
    /// What it recorded (game, other apps, microphone), from the file.
    pub kind: AudioTrackKind,
    /// The mixer slot; `None` when the track is not played (another sample rate than the first
    /// track, or beyond the mixer's three tracks).
    pub(crate) slot: Option<usize>,
}

impl TrackInfo {
    /// Whether the player mixes this track.
    pub fn playable(&self) -> bool {
        self.slot.is_some()
    }
}

/// An audio track as the player plays it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioTrack {
    pub info: TrackInfo,
    /// 0 to 1 on the slider; the mixer applies a loudness curve.
    pub volume: f32,
    pub muted: bool,
}

/// What the user hears of the mix: the listening volume and its mute. It sets no track's gain and
/// never reaches a saved trim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listening {
    /// 0 to 1 on the slider; the mixer applies the tracks' loudness curve.
    pub volume: f32,
    /// Silent, with the volume kept for the unmute.
    pub muted: bool,
}

impl Default for Listening {
    fn default() -> Self {
        Self { volume: 1.0, muted: false }
    }
}

impl Listening {
    /// One step of the volume keys and the slider's arrows. Our budget: 5 %.
    pub const STEP: f32 = 0.05;

    /// This level with `volume` clamped to 0 to 1; a value that is no number is full volume.
    #[must_use]
    pub fn with_volume(self, volume: f32) -> Self {
        let volume = if volume.is_finite() { volume.clamp(0.0, 1.0) } else { 1.0 };
        Self { volume, ..self }
    }

    /// The gain the mixer applies after the mix.
    pub fn gain(self) -> f32 {
        crate::audio::gain(self.volume, self.muted)
    }
}

/// The frame on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The video sample's index in the file.
    pub index: usize,
    /// When it is presented.
    pub at: TimeSpan,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn io(kind: io::ErrorKind, code: Option<i32>) -> MediaError {
        let source = code.map_or_else(|| io::Error::from(kind), io::Error::from_raw_os_error);
        MediaError::Io { action: "open", path: PathBuf::from("clip.mp4"), source }
    }

    #[test]
    fn media_errors_map_to_the_real_reason() {
        assert_eq!(FailReason::of(&io(io::ErrorKind::NotFound, None)), FailReason::Missing);
        assert_eq!(FailReason::of(&io(io::ErrorKind::Other, Some(32))), FailReason::Locked);
        assert_eq!(FailReason::of(&io(io::ErrorKind::Other, Some(5))), FailReason::Locked);
        assert_eq!(FailReason::of(&io(io::ErrorKind::Other, Some(23))), FailReason::Unreadable);
        assert_eq!(FailReason::of(&MediaError::Truncated("moov")), FailReason::Damaged);
        assert_eq!(FailReason::of(&MediaError::Unsupported("codec")), FailReason::Unsupported);
        assert_eq!(FailReason::of(&MediaError::NoVideo), FailReason::NoVideo);
        let decoder = MediaError::VideoDecoder { stage: "send_data", code: -22 };
        assert_eq!(FailReason::of(&decoder), FailReason::Decoder);
        // Every sentence is a plain sentence: no codes, no paths.
        for reason in [FailReason::Missing, FailReason::Locked, FailReason::Decoder] {
            let sentence = reason.sentence();
            assert!(
                sentence.ends_with('.') && !sentence.contains("error") && !sentence.contains('(')
            );
        }
    }
}
