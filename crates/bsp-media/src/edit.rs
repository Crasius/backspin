//! Edit lists (`elst`, ISO/IEC 14496-12, 8.6.6): which part of a track's media is presented and
//! when. They make trims frame-exact without re-encoding: a video track starts at the
//! keyframe before the in point and its edit begins presentation at the in frame; an audio track
//! hides the encoder's priming samples and the pre-roll frame the decoder needs.
//!
//! This crate writes one shape only: an optional empty edit (the track starts after the
//! presentation start) followed by one normal edit at rate 1. The reader accepts the same shape
//! and reports anything else as unsupported.
//!
//! Planning is pure (`plan`): every track's pts sit on one common timeline (in their own
//! timescales), and the presentation window is a pair of [`MediaTime`]s on that timeline.

use crate::track::{MediaTime, Rounding, rescale};

/// One track's edit, the shape above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Movie ticks of nothing before the track starts.
    pub empty: u64,
    /// Track ticks from the start of the media (the first sample's decode time) to the first
    /// presented tick.
    pub media_time: i64,
    /// Movie ticks presented; 0 while a fragmented recording is open (the length is unknown
    /// until it finishes and is patched in then).
    pub duration: u64,
}

/// One track's timing as the planner sees it, all in track ticks on the common timeline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EditInput {
    pub timescale: u32,
    /// The pts at media time 0.
    pub media_origin: i64,
    /// The end of the last sample.
    pub end_pts: i64,
    /// The first tick that may be presented (after priming and the source's hidden lead-in).
    pub content_start: i64,
}

/// The edit that presents `input` inside `[start, end)`; `end` `None` leaves the duration open.
/// `None` when the track has nothing inside the window.
pub(crate) fn plan(
    input: &EditInput,
    start: MediaTime,
    end: Option<MediaTime>,
    movie_timescale: u32,
) -> Option<Edit> {
    let ts = input.timescale;
    let window_start = start.rescale(ts);
    let first = window_start.max(input.content_start).max(input.media_origin);
    let duration = match end {
        Some(end) => {
            let last = end.rescale(ts).min(input.end_pts);
            if last <= first {
                return None;
            }
            ticks_to_movie(last - first, ts, movie_timescale)
        }
        None => 0,
    };
    Some(Edit {
        empty: ticks_to_movie(first - window_start, ts, movie_timescale),
        media_time: first - input.media_origin,
        duration,
    })
}

fn ticks_to_movie(ticks: i64, timescale: u32, movie_timescale: u32) -> u64 {
    u64::try_from(rescale(ticks, timescale, movie_timescale, Rounding::Nearest)).unwrap_or(0)
}

impl Edit {
    /// The edit that presents all media from its first tick (files without `elst`).
    pub const IDENTITY: Self = Self { empty: 0, media_time: 0, duration: 0 };

    /// Track ticks to add to a media pts (0 = first decode time) to get its presentation time
    /// in track ticks.
    pub fn shift(&self, timescale: u32, movie_timescale: u32) -> i64 {
        let empty = i64::try_from(self.empty).unwrap_or(i64::MAX);
        rescale(empty, movie_timescale, timescale, Rounding::Nearest)
            .saturating_sub(self.media_time)
    }

    /// The presented length in track ticks, `None` when open (to the end of the media).
    pub fn duration_ticks(&self, timescale: u32, movie_timescale: u32) -> Option<i64> {
        let duration = i64::try_from(self.duration).ok().filter(|d| *d > 0)?;
        Some(rescale(duration, movie_timescale, timescale, Rounding::Nearest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: u32 = 90_000;
    const A: u32 = 48_000;

    fn video(origin: i64, end: i64) -> EditInput {
        EditInput { timescale: V, media_origin: origin, end_pts: end, content_start: origin }
    }

    #[test]
    fn trimmed_video_starts_presentation_at_the_in_frame_after_the_keyframe() {
        // Keyframe at frame 0, in point at frame 7, out frame 20 (144 fps, 625 ticks each).
        let input = video(0, 30 * 625);
        let edit = plan(&input, MediaTime::new(7 * 625, V), Some(MediaTime::new(21 * 625, V)), V);
        assert_eq!(edit, Some(Edit { empty: 0, media_time: 7 * 625, duration: 14 * 625 }));
    }

    #[test]
    fn audio_hides_priming_and_starts_late_tracks_with_an_empty_edit() {
        // Audio whose first packet sits 1024 samples before the window (priming + pre-roll).
        let primed =
            EditInput { timescale: A, media_origin: -2048, end_pts: 48_000, content_start: -1024 };
        let window = (MediaTime::new(0, V), Some(MediaTime::new(V.into(), V)));
        let edit = plan(&primed, window.0, window.1, V).unwrap();
        assert_eq!(edit, Edit { empty: 0, media_time: 2048, duration: 90_000 });
        // Priming that reaches into the window: presentation waits for the content.
        let late =
            EditInput { timescale: A, media_origin: 0, end_pts: 48_000, content_start: 1024 };
        let edit = plan(&late, window.0, window.1, V).unwrap();
        assert_eq!(edit, Edit { empty: 1920, media_time: 1024, duration: 90_000 - 1920 });
        // A track that starts half a second into the window.
        let starts_later = EditInput {
            timescale: A,
            media_origin: 24_000,
            end_pts: 96_000,
            content_start: 24_000,
        };
        let edit = plan(&starts_later, window.0, window.1, V).unwrap();
        assert_eq!(edit, Edit { empty: 45_000, media_time: 0, duration: 45_000 });
    }

    #[test]
    fn a_track_outside_the_window_has_no_edit_and_open_windows_have_no_duration() {
        let input = video(0, 625);
        assert_eq!(plan(&input, MediaTime::new(625, V), Some(MediaTime::new(1250, V)), V), None);
        let open = plan(&video(100, 100), MediaTime::new(0, V), None, V).unwrap();
        assert_eq!(open, Edit { empty: 100, media_time: 0, duration: 0 });
    }

    #[test]
    fn shift_maps_media_time_to_presentation_time() {
        let edit = Edit { empty: 1920, media_time: 2048, duration: 0 };
        // Media tick 2048 is presented at movie time 1920 (90 kHz) = 1024 audio ticks.
        assert_eq!(2048 + edit.shift(A, V), 1024);
        assert_eq!(edit.duration_ticks(A, V), None);
        let edit = Edit { empty: 0, media_time: 0, duration: 90_000 };
        assert_eq!(edit.duration_ticks(A, V), Some(48_000));
    }
}
