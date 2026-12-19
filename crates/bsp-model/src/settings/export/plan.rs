//! What an export makes: [`plan`] turns a preset and a clip's facts into the picture, the frame
//! rate, the bitrates and the file's size. One rule for the menu's columns, the Settings table
//! and the worker's encoder settings.
//!
//! - **A bitrate preset** names the rate of its largest picture and frame rate. A smaller result
//!   gets the share its pixels a second are of that, and never more than the clip's own bitrate:
//!   a 1080p clip through "24 Mbit/s up to 1440p" gets 13.5.
//! - **A size preset** gives the video what the size leaves for the clip's length, aiming
//!   [`FIT_SHARE_PERCENT`] under it: `(size x 0.96 x 8 - sound - container) / length`. Where its
//!   picture or frame rate is "as it fits", the [`LADDER`] picks them: the first step whose least
//!   bitrate the video gets. A fixed picture or frame rate stands in for the step's. Below the
//!   last step the clip is too long for the size ([`TooLong`]).
//! - Neither ever goes above the clip's own picture, frame rate or bitrate.
//!
//! All numbers here are ours and untuned.

use serde::{Deserialize, Serialize};

use super::{ExportPreset, Limit, Picture, RateCap};
use crate::time::{HNS_PER_SEC, TimeSpan};
use crate::units::{Bitrate, ByteSize, FrameRate, FrameSize};

/// The share of a size limit the first pass aims at, in percent (ours): the encoder's constant
/// bitrate lands near its target, not on it, and the worker's fit loop catches the rest.
pub const FIT_SHARE_PERCENT: u64 = 96;

/// What the MP4 container adds a second (ours): the index of about 60 video and 47 AAC frames a
/// second at some 16 bytes each, rounded up.
pub const CONTAINER: Bitrate = Bitrate::from_kbps(16);

/// One step of the ladder: the picture's most lines, the most frames a second and the least
/// video bitrate it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub lines: u32,
    pub fps: u32,
    pub least: Bitrate,
}

/// "As it fits", best first. Frames go before lines: a shooter at 30 fps loses more than at
/// 720p \[untested\]. It stops at 1080p60, the most an H.264 stream plays reliably on phones and
/// in browsers \[untested\]. The least bitrates are ours.
pub const LADDER: [Step; 4] = [
    Step { lines: 1080, fps: 60, least: Bitrate::from_kbps(4500) },
    Step { lines: 720, fps: 60, least: Bitrate::from_kbps(2200) },
    Step { lines: 720, fps: 30, least: Bitrate::from_kbps(1200) },
    Step { lines: 480, fps: 30, least: Bitrate::from_kbps(500) },
];

/// What [`plan`] needs to know of a clip (or of the part an export takes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipFacts {
    pub size: FrameSize,
    pub frame_rate: FrameRate,
    /// The clip's video bitrate: no export gets more.
    pub bitrate: Bitrate,
    /// The length the export takes: the whole clip, or the kept part.
    pub length: TimeSpan,
    /// The sound tracks the export keeps.
    pub tracks: u32,
    /// One kept track's bitrate when copied (separate tracks).
    pub track_bitrate: Bitrate,
}

/// What an export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The picture, both sides even.
    pub size: FrameSize,
    pub frame_rate: FrameRate,
    pub video_bitrate: Bitrate,
    /// Every sound track together.
    pub sound_bitrate: Bitrate,
    /// The file's size the bitrates make over the length, the container included.
    pub bytes: ByteSize,
}

/// The clip is too long for a size preset: even the ladder's last step does not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong {
    pub length: TimeSpan,
    pub limit: ByteSize,
    /// The longest part that still fits, for "Shorten it in Trim".
    pub longest: TimeSpan,
}

/// What `preset` makes of a clip with `facts`.
pub fn plan(preset: &ExportPreset, facts: &ClipFacts) -> Result<Plan, TooLong> {
    let sound = preset.sound_cost(facts.tracks, facts.track_bitrate);
    match preset.limit {
        Limit::Bitrate(rate) => {
            Ok(by_bitrate(rate, preset.picture, preset.frame_rate, sound, facts))
        }
        Limit::Size(size) => by_size(size, preset.picture, preset.frame_rate, sound, facts),
    }
}

fn by_bitrate(
    rate: Bitrate,
    picture: Picture,
    frame_rate: RateCap,
    sound: Bitrate,
    facts: &ClipFacts,
) -> Plan {
    let size = picture_of(facts.size, picture.lines());
    let fps = rate_of(facts.frame_rate, frame_rate.fps());
    // The preset's largest picture and rate, in the clip's shape; "as it fits" reads as Source.
    let top_size = shape_at(facts.size, picture.lines());
    let top_fps = frame_rate.fps().map_or(facts.frame_rate, FrameRate::fps);
    let out = pixel_rate(size, fps);
    let top = pixel_rate(top_size, top_fps);
    let shared = (u128::from(rate.as_bps()) * out).checked_div(top).unwrap_or(0);
    let video = to_bitrate(shared).min(facts.bitrate);
    finish(size, fps, video, sound, facts.length)
}

fn by_size(
    limit: ByteSize,
    picture: Picture,
    frame_rate: RateCap,
    sound: Bitrate,
    facts: &ClipFacts,
) -> Result<Plan, TooLong> {
    let budget = u128::from(limit.as_bytes()) * 8 * u128::from(FIT_SHARE_PERCENT) / 100;
    let hns = u128::try_from(facts.length.as_hns()).unwrap_or(0);
    let beside = u128::from(sound.as_bps()) + u128::from(CONTAINER.as_bps());
    // Bits a second the video may take; a length of zero leaves it the whole budget's worth.
    let video = budget
        .saturating_mul(hns_per_sec())
        .checked_div(hns)
        .map_or(u128::MAX, |total| total.saturating_sub(beside));
    for step in LADDER {
        if video < u128::from(step.least.as_bps()) {
            continue;
        }
        let lines = if picture == Picture::AsItFits { Some(step.lines) } else { picture.lines() };
        let fps = if frame_rate == RateCap::AsItFits { Some(step.fps) } else { frame_rate.fps() };
        let size = picture_of(facts.size, lines);
        let rate = rate_of(facts.frame_rate, fps);
        let video = to_bitrate(video).min(facts.bitrate);
        return Ok(finish(size, rate, video, sound, facts.length));
    }
    let [.., last] = LADDER;
    let floor = beside + u128::from(last.least.as_bps());
    let longest = budget.saturating_mul(hns_per_sec()) / floor;
    let longest = TimeSpan::from_hns(i64::try_from(longest).unwrap_or(i64::MAX));
    Err(TooLong { length: facts.length, limit, longest })
}

/// The plan with the file's size the bitrates make over `length`.
pub(super) fn finish(
    size: FrameSize,
    frame_rate: FrameRate,
    video: Bitrate,
    sound: Bitrate,
    length: TimeSpan,
) -> Plan {
    let total =
        u64::from(video.as_bps()) + u64::from(sound.as_bps()) + u64::from(CONTAINER.as_bps());
    let total = Bitrate::from_bps(u32::try_from(total).unwrap_or(u32::MAX));
    Plan {
        size,
        frame_rate,
        video_bitrate: video,
        sound_bitrate: sound,
        bytes: total.bytes_over(length),
    }
}

/// The clip's picture at `lines` at most: the width follows its shape, both sides even.
pub(super) fn picture_of(clip: FrameSize, lines: Option<u32>) -> FrameSize {
    match lines {
        Some(lines) if lines < clip.height => shape_at(clip, Some(lines)),
        _ => clip,
    }
}

/// The clip's shape at `lines` (`None`: the clip itself), even larger than the clip: the width
/// rounded to the nearest even number.
pub(super) fn shape_at(clip: FrameSize, lines: Option<u32>) -> FrameSize {
    let Some(lines) = lines.filter(|_| clip.height > 0) else { return clip };
    let width = u64::from(clip.width) * u64::from(lines);
    let even = (width + u64::from(clip.height)) / (2 * u64::from(clip.height)) * 2;
    FrameSize::new(u32::try_from(even).unwrap_or(u32::MAX).max(2), lines)
}

/// The clip's frame rate at `fps` at most.
pub(super) fn rate_of(clip: FrameRate, fps: Option<u32>) -> FrameRate {
    match fps {
        Some(fps) if u64::from(clip.num) > u64::from(fps) * u64::from(clip.den) => {
            FrameRate::fps(fps)
        }
        _ => clip,
    }
}

/// Pixels a second, in millionths: a rate of `num / den` frames is counted as
/// `num * 1_000_000 / den`, so a 60000/1001 clip keeps its fraction in the share.
pub(super) fn pixel_rate(size: FrameSize, rate: FrameRate) -> u128 {
    let pixels = u128::from(size.width) * u128::from(size.height);
    (pixels * u128::from(rate.num) * 1_000_000).checked_div(u128::from(rate.den)).unwrap_or(0)
}

pub(super) fn to_bitrate(bps: u128) -> Bitrate {
    Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX))
}

fn hns_per_sec() -> u128 {
    u128::try_from(HNS_PER_SEC).unwrap_or(10_000_000)
}
