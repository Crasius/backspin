//! The two writers: [`ClipWriter`] and [`SourcedClip`] (a complete MP4 with `moov` before
//! `mdat`, for clips and trims, from samples in memory or lent by a [`SampleSource`]) and
//! [`FragmentWriter`] (fragmented MP4 for long recordings, crash-safe, PL-08), and the shared
//! validation of their input.

mod clip;
mod direct;
mod fragment;
mod fragment_track;
mod moof;
pub(crate) mod moov;
mod mp4;
pub(crate) mod sample_entry;

pub use clip::{
    ClipSummary, ClipTrack, ClipWriter, SourcedClip, SourcedTrack, TrackSummary, Window,
};
pub use fragment::{Durability, FragmentWriter, RecordingSummary};
pub use mp4::{SampleMeta, SampleSource};
pub(crate) use mp4::{TrackInput, write_mp4};

use crate::error::{MediaError, Result};
use crate::track::TrackSpec;

/// At most one video track and three audio tracks (game, other apps, microphone).
pub(crate) const MAX_AUDIO_TRACKS: usize = 3;

/// Checks the track mix: one or more tracks, at most one video and three audio tracks.
pub(crate) fn check_track_mix<'a>(specs: impl Iterator<Item = &'a TrackSpec>) -> Result<()> {
    let (mut video, mut audio) = (0, 0);
    for spec in specs {
        if spec.is_video() {
            video += 1;
        } else {
            audio += 1;
        }
    }
    if video + audio == 0 {
        return Err(MediaError::InvalidInput("no tracks"));
    }
    if video > 1 || audio > MAX_AUDIO_TRACKS {
        return Err(MediaError::InvalidInput("at most one video and three audio tracks"));
    }
    Ok(())
}

/// The duration of a sample from its successor's pts, or `fallback` for the last sample.
pub(crate) fn sample_duration(pts: i64, next_pts: Option<i64>, fallback: u32) -> Result<u32> {
    let Some(next) = next_pts else {
        return if fallback > 0 {
            Ok(fallback)
        } else {
            Err(MediaError::InvalidInput("zero duration"))
        };
    };
    let delta = next.checked_sub(pts).ok_or(MediaError::InvalidInput("pts out of range"))?;
    if delta <= 0 {
        return Err(MediaError::InvalidInput("timestamps must increase within a track"));
    }
    u32::try_from(delta).map_err(|_| MediaError::InvalidInput("gap between samples too long"))
}
