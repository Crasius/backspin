//! Seek planning, pure: which samples a seek decodes and what of their output it drops.
//!
//! Times: a track's samples carry media ticks (0 = its first decode time); its edit list maps them
//! to presentation time ([`Timing::time_of`], [`Timing::media_at`]), and only the presented range
//! shows. A trimmed clip starts at the keyframe before its in point, so its first presented frame
//! may lie after a hidden lead-in; a clip's audio hides the encoder's priming the same way.
//!
//! - Video ([`VideoIndex::plan`]): the target is the sample presented at the requested time,
//!   clamped to the presented samples; decoding starts at the keyframe at or before it and every
//!   frame before the target is dropped (or kept as a stepping neighbour). A keyframe seek
//!   (scrubbing) shows the keyframe itself, or the first presented frame when the keyframe lies in
//!   a hidden lead-in. The UI plans with the index (it needs the frames' times for steps and the
//!   due queue anyway) and sends the decode thread sample indices.
//! - Audio ([`plan_audio`]): AAC needs the packet before the target decoded first (its overlap
//!   feeds the next one), so that pre-roll packet's output is dropped whole; the first kept packet
//!   drops the frames before the target. A track that starts later than the target (an empty edit,
//!   or priming that reaches into the window) starts with silence, so every track's ring stays on
//!   the one timeline the mixer sums.

use std::ops::RangeInclusive;

use bsp_media::{MediaTime, SampleInfo, Track};
use bsp_model::time::TimeSpan;

/// A track's timing as the planner sees it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing<'a> {
    pub samples: &'a [SampleInfo],
    pub timescale: u32,
    /// Ticks to add to a media tick for its presentation time (`Track::shift`).
    pub shift: i64,
    /// The presented media range `[start, end)` (`Track::presented_range`).
    pub presented: (i64, i64),
}

/// The samples a video seek decodes: `keyframe..=target`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VideoSeek {
    pub keyframe: usize,
    pub target: usize,
}

/// The video samples' presentation times and keyframes: 8 bytes per frame plus one index per
/// keyframe (1.7 MB for an hour at 60 fps), shared by the UI and the decode thread.
#[derive(Debug)]
pub(crate) struct VideoIndex {
    /// Per sample, in decode order; AV1 temporal units present in that order, so increasing.
    times: Vec<TimeSpan>,
    keyframes: Vec<usize>,
    presented: RangeInclusive<usize>,
}

/// Where one audio track starts after a seek.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AudioSeek {
    /// Frames of silence before the track's first presented frame.
    pub pad: u64,
    /// The packet decoded first and dropped whole (the decoder's pre-roll); none at the track's
    /// first packet.
    pub preroll: Option<usize>,
    /// The first packet whose output plays.
    pub first: usize,
    /// Frames dropped from the start of that packet's output.
    pub skip: u64,
    /// The media tick where the presented range ends: output stops there.
    pub end: i64,
}

impl<'a> Timing<'a> {
    pub(crate) fn of(track: &'a Track) -> Self {
        Self {
            samples: &track.samples,
            timescale: track.timescale(),
            shift: track.shift(),
            presented: track.presented_range(),
        }
    }

    /// The media tick presented at `at`.
    pub(crate) fn media_at(&self, at: TimeSpan) -> i64 {
        MediaTime::from_span(at, self.timescale).value.saturating_sub(self.shift)
    }

    /// When media tick `pts` is presented.
    pub(crate) fn time_of(&self, pts: i64) -> TimeSpan {
        MediaTime::new(pts.saturating_add(self.shift), self.timescale).as_span()
    }

    /// The sample presented at media tick `pts`: the last one starting at or before it.
    pub(crate) fn sample_at(&self, pts: i64) -> Option<usize> {
        self.samples.partition_point(|sample| sample.pts <= pts).checked_sub(1)
    }

    /// The samples that show: from the one on screen at the presented start to the last one
    /// starting before the presented end.
    pub(crate) fn presented_samples(&self) -> Option<RangeInclusive<usize>> {
        let (start, end) = self.presented;
        let first = self.sample_at(start).unwrap_or(0);
        let last = self.sample_at(end.saturating_sub(1))?;
        (first <= last && last < self.samples.len()).then_some(first..=last)
    }
}

impl VideoIndex {
    /// `None` when the track presents nothing or its first presented frame has no keyframe
    /// before it (a damaged file).
    pub(crate) fn new(timing: &Timing<'_>) -> Option<Self> {
        let presented = timing.presented_samples()?;
        let time = |sample: &SampleInfo| timing.time_of(sample.pts);
        let mut times: Vec<TimeSpan> = timing.samples.iter().map(time).collect();
        // A clip may start in the middle of a frame: that one starts with it.
        if let Some(first) = times.get_mut(*presented.start()) {
            *first = (*first).max(timing.time_of(timing.presented.0));
        }
        let keyframes: Vec<usize> = (0..timing.samples.len())
            .filter(|&index| timing.samples.get(index).is_some_and(|sample| sample.keyframe))
            .collect();
        let index = Self { times, keyframes, presented };
        index.keyframe_at_or_before(*index.presented.start())?;
        Some(index)
    }

    /// The keyframes and when each is presented, in decode order.
    pub(crate) fn keyframe_times(&self) -> impl Iterator<Item = (usize, TimeSpan)> + '_ {
        self.keyframes.iter().filter_map(|&index| Some((index, self.time(index)?)))
    }

    /// The presented samples.
    pub(crate) fn presented(&self) -> &RangeInclusive<usize> {
        &self.presented
    }

    /// When sample `index` is presented.
    pub(crate) fn time(&self, index: usize) -> Option<TimeSpan> {
        self.times.get(index).copied()
    }

    /// The presented sample on screen at `at`: the last one starting at or before it, clamped to
    /// the presented samples.
    pub(crate) fn sample_at(&self, at: TimeSpan) -> usize {
        let (first, last) = (*self.presented.start(), *self.presented.end());
        self.times.partition_point(|time| *time <= at).saturating_sub(1).clamp(first, last)
    }

    pub(crate) fn keyframe_at_or_before(&self, index: usize) -> Option<usize> {
        let after = self.keyframes.partition_point(|&keyframe| keyframe <= index);
        self.keyframes.get(after.checked_sub(1)?).copied()
    }

    /// The first keyframe after sample `index`.
    pub(crate) fn keyframe_after(&self, index: usize) -> Option<usize> {
        let after = self.keyframes.partition_point(|&keyframe| keyframe <= index);
        self.keyframes.get(after).copied()
    }

    /// The samples to decode for the frame presented at `at`; `exact` false shows the keyframe
    /// before it instead (module doc).
    pub(crate) fn plan(&self, at: TimeSpan, exact: bool) -> Option<VideoSeek> {
        let wanted = self.sample_at(at);
        let keyframe = self.keyframe_at_or_before(wanted)?;
        let target = if exact { wanted } else { keyframe.max(*self.presented.start()) };
        Some(VideoSeek { keyframe, target })
    }
}

/// Where an audio track starts for presentation time `at`; `None` when it has nothing left to
/// present from there.
pub(crate) fn plan_audio(timing: &Timing<'_>, at: TimeSpan) -> Option<AudioSeek> {
    let (start, end) = timing.presented;
    let wanted = timing.media_at(at);
    if wanted >= end {
        return None;
    }
    let from = wanted.max(start);
    let first = timing.sample_at(from)?;
    let first_pts = timing.samples.get(first)?.pts;
    Some(AudioSeek {
        pad: u64::try_from(from - wanted).unwrap_or(0),
        preroll: first.checked_sub(1),
        first,
        skip: u64::try_from(from - first_pts).unwrap_or(0),
        end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `count` samples `duration` ticks apart from pts 0, a keyframe every `gop`.
    fn samples(count: usize, duration: u32, gop: usize) -> Vec<SampleInfo> {
        (0..count)
            .map(|i| SampleInfo {
                offset: 0,
                size: 1,
                pts: i64::try_from(i).unwrap() * i64::from(duration),
                duration,
                keyframe: i % gop == 0,
            })
            .collect()
    }

    /// The bsp-media fixture's video: 90 frames at 30 fps on a 90 kHz base, a GOP of 30.
    fn video(samples: &[SampleInfo], presented: (i64, i64), shift: i64) -> Timing<'_> {
        Timing { samples, timescale: 90_000, shift, presented }
    }

    fn frame(n: i64) -> TimeSpan {
        TimeSpan::from_hns(n * 10_000_000 / 30)
    }

    #[test]
    fn a_video_seek_decodes_from_the_keyframe_to_the_presented_frame() {
        let table = samples(90, 3000, 30);
        let index = VideoIndex::new(&video(&table, (0, 270_000), 0)).unwrap();
        let exact = |at| index.plan(at, true).unwrap();
        // A frame in the second GOP, a time between two frames, and the edges.
        assert_eq!(exact(frame(45)), VideoSeek { keyframe: 30, target: 45 });
        assert_eq!(
            exact(frame(45) + TimeSpan::from_millis(10)),
            VideoSeek { keyframe: 30, target: 45 }
        );
        assert_eq!(
            exact(frame(46) - TimeSpan::from_hns(1)),
            VideoSeek { keyframe: 30, target: 45 }
        );
        assert_eq!(exact(TimeSpan::from_secs(99)), VideoSeek { keyframe: 60, target: 89 });
        assert_eq!(exact(TimeSpan::from_secs(-1)), VideoSeek { keyframe: 0, target: 0 });
        // Scrubbing shows the keyframe at once.
        assert_eq!(index.plan(frame(45), false), Some(VideoSeek { keyframe: 30, target: 30 }));
        assert_eq!((index.time(45), index.keyframe_after(45)), (Some(frame(45)), Some(60)));
        assert_eq!(index.keyframe_after(60), None);
    }

    #[test]
    fn a_trimmed_clip_shows_its_in_frame_first_and_never_its_hidden_lead_in() {
        // In frame 7, out frame 20: the edit starts presentation at frame 7's tick.
        let table = samples(30, 3000, 30);
        let timing = video(&table, (21_000, 63_000), -21_000);
        assert_eq!(timing.presented_samples(), Some(7..=20));
        let index = VideoIndex::new(&timing).unwrap();
        assert_eq!(index.plan(TimeSpan::ZERO, true), Some(VideoSeek { keyframe: 0, target: 7 }));
        // The keyframe lies in the lead-in: a keyframe seek decodes up to the first shown frame.
        assert_eq!(index.plan(frame(3), false), Some(VideoSeek { keyframe: 0, target: 7 }));
        // Past the out frame: the last presented one.
        assert_eq!(index.plan(frame(15), true), Some(VideoSeek { keyframe: 0, target: 20 }));
        assert_eq!(index.time(7), Some(TimeSpan::ZERO));
        // The edit starts in the middle of frame 7: its rest shows from the start on.
        let within = VideoIndex::new(&video(&table, (22_500, 63_000), -22_500)).unwrap();
        assert_eq!(within.presented(), &(7..=20));
        assert_eq!(
            (within.time(7), within.time(8)),
            (Some(TimeSpan::ZERO), Some(TimeSpan::from_hns(166_667)))
        );
        // A stream that does not start on a keyframe is damaged.
        let broken: Vec<_> = table.iter().map(|s| SampleInfo { keyframe: false, ..*s }).collect();
        assert!(VideoIndex::new(&video(&broken, (0, 90_000), 0)).is_none());
    }

    #[test]
    fn an_audio_seek_pre_rolls_one_packet_and_skips_to_the_target() {
        // 48 kHz AAC whose first packet is priming, hidden by the edit (media time 1024).
        let table = samples(142, 1024, 1);
        let timing =
            Timing { samples: &table, timescale: 48_000, shift: -1024, presented: (1024, 145_408) };
        let start = plan_audio(&timing, TimeSpan::ZERO).unwrap();
        assert_eq!(start, AudioSeek { pad: 0, preroll: Some(0), first: 1, skip: 0, end: 145_408 });
        let inside = plan_audio(&timing, TimeSpan::from_millis(10)).unwrap();
        assert_eq!((inside.first, inside.skip), (1, 480));
        // One second in: 48 000 + 1024 = packet 47 (48 128) plus 896 frames.
        let later = plan_audio(&timing, TimeSpan::from_secs(1)).unwrap();
        assert_eq!((later.preroll, later.first, later.skip), (Some(46), 47, 896));
        assert_eq!(plan_audio(&timing, TimeSpan::from_secs(4)), None, "past the end");
    }

    #[test]
    fn a_track_that_starts_later_begins_with_silence() {
        // An empty edit of half a second (24 000 ticks) before one second of sound.
        let table = samples(47, 1024, 1);
        let timing =
            Timing { samples: &table, timescale: 48_000, shift: 24_000, presented: (0, 48_000) };
        let start = plan_audio(&timing, TimeSpan::ZERO).unwrap();
        assert_eq!(start, AudioSeek { pad: 24_000, preroll: None, first: 0, skip: 0, end: 48_000 });
        let inside = plan_audio(&timing, TimeSpan::from_secs(1)).unwrap();
        assert_eq!((inside.pad, inside.first, inside.skip), (0, 23, 24_000 - 23 * 1024));
        assert_eq!(plan_audio(&timing, TimeSpan::from_secs(2)), None);
    }
}
