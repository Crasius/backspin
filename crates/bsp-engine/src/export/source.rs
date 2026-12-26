//! What an export reads: the clip's video and sound, and its input track.
//!
//! - **Frames.** The part an export takes is the frames the clip presents, first to last, or
//!   the frames a job's range names by their times, as Trim does (`bsp_media::trim`): the frame
//!   presented at its start through the one presented at its end. They are decoded and encoded
//!   again; the decode starts at the keyframe at or before the first of them, and what lies
//!   before it (the hidden lead-in of a trimmed clip, the frames before a range) is decoded and
//!   dropped. Without a frame-rate cut a frame's time in the new file is its time in the clip,
//!   from the part's first frame, in the source track's own ticks, so no time is rounded.
//! - **Sound, copied.** Each kept audio track keeps the samples that cover the part, as bytes,
//!   with one AAC frame of decoder pre-roll before it and as many more as the encoder's priming
//!   reaches back. The new track presents from the same tick the clip did
//!   ([`AudioPlan::spec`] names the hidden ticks before it as its priming, which is how
//!   `bsp_media::SourcedClip` takes a track's first presented tick). A mixed track is
//!   `super::mix`'s.
//! - **Picture.** Eight bits, in 4:2:0 or 4:4:4: the GPU's decoder reads both, and the
//!   export makes 4:2:0 of a 4:4:4 picture (`super::blend`, Fill). A 10-bit clip would need the
//!   HDR path and an odd size no hardware encoder takes; both are refused with their reason
//!   ([`Clip::open`]). An export that keeps the picture's bytes takes every clip
//!   ([`Clip::find`]).
//!   "Save with overlay" refuses a 4:4:4 clip too (`super::fit`).
//! - **Input.** The companion `<stem>.bspinput` is read a window at a time around the frame's
//!   time ([`Input::track_at`]): the span reaches back as far as any model reads
//!   (`bsp_input::look::HISTORY_MS`, and the caps' settled time), so the picture is the one the
//!   editor shows whatever span it holds, and a recording of hours costs one window in memory.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use bsp_input::file::{ChunkIndex, Overview};
use bsp_input::look::{HISTORY_MS, SETTLED_MS};
use bsp_input::track::Track as InputTrack;
use bsp_media::codec::av1::Chroma;
use bsp_media::{MediaTime, Mp4File, SampleMeta, Track, TrackSpec, VideoSpec, Window};
use bsp_model::clip::Trim;
use bsp_model::time::{HNS_PER_SEC, TimeSpan};
use bsp_model::units::{Bitrate, FrameSize};
use bsp_store::library::input::input_path;

use super::ExportError;

/// How much of the input track is read at once, in milliseconds. Ours: half a minute of an
/// 8 kHz mouse is about 0.4 MB.
const INPUT_WINDOW_MS: u32 = 30_000;

/// The clip's video as the export reads it (module doc, Frames).
pub(crate) struct Clip {
    pub file: Mp4File,
    /// The video's track index, its sample table and its spec.
    pub video: usize,
    pub track: Track,
    pub spec: VideoSpec,
    /// The keyframe the decode starts at, and the first and last frame of the part.
    pub key: usize,
    pub first: usize,
    pub last: usize,
}

impl Clip {
    /// [`Clip::find`] of a clip whose picture is encoded again: refused when no encoder takes
    /// it (module doc, Picture).
    pub(crate) fn open(path: &Path, range: Option<Trim>) -> Result<Self, ExportError> {
        let clip = Self::find(path, range)?;
        let spec = &clip.spec;
        if spec.config.info().bit_depth > 8 {
            return Err(ExportError::TenBit);
        }
        if spec.width % 2 != 0 || spec.height % 2 != 0 || spec.width == 0 || spec.height == 0 {
            return Err(ExportError::Picture("an even size"));
        }
        Ok(clip)
    }

    /// Opens the clip at `path` for the part `range` names (`None`: all it presents).
    pub(crate) fn find(path: &Path, range: Option<Trim>) -> Result<Self, ExportError> {
        let file = Mp4File::open(path)?;
        if file.truncated() {
            return Err(ExportError::Picture("a complete file"));
        }
        let video = file.video_track().ok_or(bsp_media::MediaError::NoVideo)?;
        let track = file.track(video).ok_or(bsp_media::MediaError::NoVideo)?;
        let spec = track.spec.as_video().ok_or(bsp_media::MediaError::NoVideo)?;
        let (start, end) = track.presented_range();
        let none = ExportError::Picture("a presented frame");
        let first = track.samples.partition_point(|sample| sample.pts < start);
        let last = track.sample_at(end - 1).filter(|last| *last >= first).ok_or(none)?;
        let (first, last) = range.map_or((first, last), |range| {
            // The frame presented at a time, as Trim finds it.
            let frame_at = |at: TimeSpan| {
                let found = track.sample_at(track.media_pts_at(at).max(start));
                found.unwrap_or(first).clamp(first, last)
            };
            (frame_at(range.start), frame_at(range.end))
        });
        if last < first {
            return Err(ExportError::Picture("a part that ends after it starts"));
        }
        let key = track
            .keyframe_at_or_before(first)
            .ok_or(ExportError::Picture("a keyframe before its first frame"))?;
        let (track, spec) = (track.clone(), spec.clone());
        Ok(Self { file, video, track, spec, key, first, last })
    }

    /// The frames of the part.
    pub(crate) const fn frames(&self) -> usize {
        self.last - self.first + 1
    }

    /// Whether the picture is 4:4:4.
    pub(crate) fn is_full_chroma(&self) -> bool {
        matches!(self.spec.config.info().chroma, Chroma::Yuv444)
    }

    pub(crate) const fn size(&self) -> FrameSize {
        FrameSize::new(self.spec.width, self.spec.height)
    }

    /// When each frame of the part starts, from the first one's start, and where the last one
    /// ends, in the video's ticks: what a frame-rate cut picks from (`super::pick`).
    pub(crate) fn starts(&self) -> (Vec<i64>, i64) {
        let frames = self.track.samples.get(self.first..=self.last).unwrap_or(&[]);
        let origin = frames.first().map_or(0, |sample| sample.pts);
        let (start, end) = self.part();
        (frames.iter().map(|sample| sample.pts - origin).collect(), end - start)
    }

    /// The part's length.
    pub(crate) fn length(&self) -> TimeSpan {
        let (start, end) = self.part();
        self.track.spec.span(end - start)
    }

    /// When the part starts and ends, from the clip's presentation start.
    pub(crate) fn shown(&self) -> (TimeSpan, TimeSpan) {
        let (start, end) = self.part();
        (self.track.spec.span(start), self.track.spec.span(end))
    }

    /// When sample `index` is presented, from the clip's presentation start: the time the
    /// editor's player gives the frame.
    pub(crate) fn presented_at(&self, index: usize) -> TimeSpan {
        let track = &self.track;
        track
            .samples
            .get(index)
            .map_or(TimeSpan::ZERO, |sample| track.presentation_time(sample.pts))
    }

    /// The video's bitrate as the file holds it: its samples' bytes over their time.
    pub(crate) fn bitrate(&self) -> Bitrate {
        let track = &self.track;
        let bytes: u64 = track.samples.iter().map(|sample| u64::from(sample.size)).sum();
        let hns = track.spec.span(track.media_end()).as_hns().max(1).unsigned_abs();
        let bps = u128::from(bytes) * 8 * u128::from(HNS_PER_SEC.unsigned_abs()) / u128::from(hns);
        Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX).max(1))
    }

    /// The part's first tick and the tick after its last, on the clip's presentation timeline
    /// in the video's ticks.
    pub(crate) fn part(&self) -> (i64, i64) {
        let track = &self.track;
        let shift = track.shift();
        let (_, presented_end) = track.presented_range();
        let first = track.samples.get(self.first).map_or(0, |sample| sample.pts);
        let end = track.samples.get(self.last).map_or(presented_end, |sample| {
            (sample.pts + i64::from(sample.duration)).min(presented_end)
        });
        (first + shift, end + shift)
    }

    /// The new file's window when it keeps the clip's frame times: from its first frame to the
    /// end of its last.
    pub(crate) fn window(&self) -> Window {
        let (start, end) = self.part();
        let timescale = self.track.timescale();
        Window { start: MediaTime::new(0, timescale), end: MediaTime::new(end - start, timescale) }
    }

    /// The time and length of presented frame `frame` (0 the first) in the new file, in the
    /// video's ticks.
    pub(crate) fn frame_time(&self, frame: usize) -> Option<(i64, u32)> {
        let track = &self.track;
        let first = track.samples.get(self.first)?.pts;
        let sample = track.samples.get(self.first + frame)?;
        Some((sample.pts - first, sample.duration))
    }

    /// The copied audio tracks of the new file, in the clip's order. `keep` holds one flag per
    /// audio track of the clip, a track past its end being kept; a track that presents nothing
    /// in the part is left out.
    pub(crate) fn audio(&self, keep: &[bool]) -> Vec<AudioPlan> {
        let (start, end) = self.part();
        let video_ticks = self.track.timescale();
        let tracks = self.file.audio_tracks().enumerate();
        tracks
            .filter(|(position, _)| keep.get(*position).copied().unwrap_or(true))
            .filter_map(|(_, index)| {
                let track = self.file.track(index)?;
                AudioPlan::new(index, track, (start, end), video_ticks)
            })
            .collect()
    }
}

/// One audio track of the new file (module doc, Sound).
pub(crate) struct AudioPlan {
    /// The source's track index and the first sample kept.
    pub track: usize,
    pub first: usize,
    /// The track's spec, its priming the ticks hidden before the first presented one.
    pub spec: TrackSpec,
    /// The kept samples on the new file's timeline.
    pub samples: Vec<SampleMeta>,
}

impl AudioPlan {
    /// The part of `track` that covers `[start, end)` of the presentation timeline, given in
    /// ticks of `video_ticks` a second.
    fn new(
        index: usize,
        track: &Track,
        (start, end): (i64, i64),
        video_ticks: u32,
    ) -> Option<Self> {
        let audio = track.spec.as_audio()?;
        let ticks = track.timescale();
        let shift = track.shift();
        let (presented_start, presented_end) = track.presented_range();
        let origin = MediaTime::new(start, video_ticks).rescale_floor(ticks);
        let low = (origin - shift).max(presented_start);
        let high =
            (MediaTime::new(end, video_ticks).rescale_ceil(ticks) - shift).min(presented_end);
        if high <= low {
            return None;
        }
        let last = track.sample_at(high - 1)?;
        let priming = i64::from(audio.priming);
        let mut first = track.sample_at(low).unwrap_or(0).saturating_sub(1);
        while first > 0 && track.samples.get(first).is_some_and(|sample| sample.pts + priming > low)
        {
            first -= 1;
        }
        let kept = track.samples.get(first..=last.max(first))?;
        let hidden = low - kept.first()?.pts;
        let mut audio = audio.clone();
        audio.priming = u32::try_from(hidden.max(0)).ok()?;
        let samples = kept
            .iter()
            .map(|sample| SampleMeta {
                size: sample.size,
                pts: sample.pts + shift - origin,
                duration: sample.duration,
                keyframe: sample.keyframe,
            })
            .collect();
        Some(Self { track: index, first, spec: TrackSpec::Audio(audio), samples })
    }

    /// The bytes of the kept samples.
    pub(crate) fn bytes(&self) -> u64 {
        self.samples.iter().map(|sample| u64::from(sample.size)).sum()
    }
}

/// The clip's input track (module doc, Input).
pub(crate) struct Input {
    reader: BufReader<File>,
    index: ChunkIndex,
    pub overview: Overview,
    /// Time 0 of the track lies this long before the video's first frame.
    pub lead_ms: u32,
    span: InputTrack,
    /// The track time the span was read for: from its start to its end.
    covered: Option<(u32, u32)>,
}

impl Input {
    /// Opens the companion of the clip whose video is `video`, for the part presented from
    /// `from` to `to` of the video's time.
    pub(crate) fn open(
        video: &Path,
        (from, to): (TimeSpan, TimeSpan),
    ) -> Result<Self, ExportError> {
        let file = File::open(input_path(video)).map_err(|_| ExportError::NoInput)?;
        let mut reader = BufReader::new(file);
        let index = ChunkIndex::scan(&mut reader).map_err(|_| ExportError::NoInput)?;
        let lead_ms = index.header().lead_ms;
        let track_ms = |at: TimeSpan| {
            u32::try_from(at.as_millis().max(0)).unwrap_or(u32::MAX).saturating_add(lead_ms)
        };
        let span = (track_ms(from), track_ms(to));
        let overview =
            Overview::scan(&index, &mut reader, span, 0).map_err(|_| ExportError::NoInput)?;
        Ok(Self { reader, index, overview, lead_ms, span: InputTrack::default(), covered: None })
    }

    /// Track time of the video time `at`.
    pub(crate) fn track_ms(&self, at: TimeSpan) -> u32 {
        u32::try_from(at.as_millis().max(0)).unwrap_or(u32::MAX).saturating_add(self.lead_ms)
    }

    /// The span of the track that holds what a frame at track time `at_ms` draws from.
    pub(crate) fn track_at(&mut self, at_ms: u32) -> Result<&InputTrack, ExportError> {
        let back = HISTORY_MS.max(u32::from(SETTLED_MS));
        let needed = at_ms.saturating_sub(back);
        let holds = self.covered.is_some_and(|(from, to)| from <= needed && at_ms < to);
        if !holds {
            let to = at_ms.saturating_add(INPUT_WINDOW_MS);
            self.index
                .load(&mut self.reader, needed, to, &mut self.span)
                .map_err(|_| ExportError::NoInput)?;
            self.covered = Some((needed, to));
        }
        Ok(&self.span)
    }
}

#[cfg(test)]
mod tests {
    use bsp_media::test_support::{self, AAC_FRAME, PRIMING, TempDir, frames};
    use bsp_model::clip::AudioTrackKind;

    use super::*;

    #[test]
    fn a_whole_clip_keeps_every_frame_and_every_audio_sample_at_its_time() {
        let dir = TempDir::new("export-source-whole");
        let path = dir.join("clip.mp4");
        test_support::write_clip(&path, &[AudioTrackKind::Game], None);
        let clip = Clip::open(&path, None).unwrap();
        assert_eq!((clip.key, clip.first, clip.frames()), (0, 0, test_support::FRAMES));
        assert_eq!(clip.frame_time(0), Some((0, clip.track.samples[0].duration)));
        assert_eq!(clip.presented_at(30), frames(30));
        let source = clip.file.track(clip.file.audio_tracks().next().unwrap()).unwrap();
        let audio = clip.audio(&[]);
        let [plan] = audio.as_slice() else { panic!("one audio track") };
        assert_eq!(plan.first, 0, "from the track's first sample");
        // The new track hides what the clip hid: the encoder's priming.
        let hidden = plan.spec.as_audio().unwrap().priming;
        assert_eq!(hidden, PRIMING);
        assert_eq!(i64::from(hidden), source.presented_range().0);
        assert_eq!(plan.samples.len(), source.samples.len(), "every sample of the track");
        assert!(
            plan.samples.windows(2).all(|pair| pair[1].pts - pair[0].pts == i64::from(AAC_FRAME))
        );
    }

    #[test]
    fn a_trimmed_clip_exports_its_presented_frames_from_the_keyframe_before() {
        let dir = TempDir::new("export-source-trimmed");
        let (whole, cut) = (dir.join("whole.mp4"), dir.join("cut.mp4"));
        test_support::write_clip(&whole, &[AudioTrackKind::Game], None);
        // Frames 40 to 69: the keyframe before is frame 30.
        bsp_media::trim(&whole, &cut, frames(40), frames(69), &[true]).unwrap();
        let clip = Clip::open(&cut, None).unwrap();
        assert_eq!((clip.key, clip.first, clip.frames()), (0, 10, 30));
        assert_eq!(clip.presented_at(clip.first), TimeSpan::ZERO);
        assert_eq!(clip.frame_time(0).map(|(pts, _)| pts), Some(0));
        assert_eq!(clip.window().end.as_span(), frames(30));
        let source = clip.file.track(clip.file.audio_tracks().next().unwrap()).unwrap();
        let audio = clip.audio(&[true]);
        let plan = audio.first().unwrap();
        // The first presented tick of the new track is the cut clip's.
        let first = plan.samples[0].pts + i64::from(plan.spec.as_audio().unwrap().priming);
        let (start, _) = source.presented_range();
        assert_eq!(first, start + source.shift());
    }

    #[test]
    fn a_range_takes_the_frames_presented_at_its_ends_and_the_sound_under_them() {
        let dir = TempDir::new("export-source-range");
        let path = dir.join("clip.mp4");
        let kinds = [AudioTrackKind::Game, AudioTrackKind::Microphone];
        test_support::write_clip(&path, &kinds, None);
        // Frames 40 through 69, named by their times as Trim names them; the keyframe before
        // is frame 30.
        let range = Trim { start: frames(40), end: frames(69) };
        let clip = Clip::open(&path, Some(range)).unwrap();
        assert_eq!((clip.key, clip.first, clip.last, clip.frames()), (30, 40, 69, 30));
        assert_eq!(clip.length(), frames(30));
        assert_eq!(clip.shown(), (frames(40), frames(70)));
        assert_eq!(clip.frame_time(0).map(|(pts, _)| pts), Some(0));
        assert_eq!(clip.window().end.as_span(), frames(30));
        let (starts, end) = clip.starts();
        let ticks = i64::from(clip.track.samples[0].duration);
        assert_eq!((starts.len(), starts[1], end), (30, ticks, 30 * ticks));
        // The copied sound: only the kept track, from the part's first tick.
        let audio = clip.audio(&[false, true]);
        let [plan] = audio.as_slice() else { panic!("the microphone alone") };
        let source = clip.file.track(plan.track).unwrap();
        assert_eq!(source.spec.as_audio().unwrap().kind, AudioTrackKind::Microphone);
        let first = plan.samples[0].pts + i64::from(plan.spec.as_audio().unwrap().priming);
        assert!((0..=1).contains(&first), "presents from the part's start: {first}");
        assert!(plan.samples.len() < source.samples.len() / 2, "a third of the clip's sound");
        // Times past the clip's ends name its first and its last frame; a part that ends
        // before it starts is none.
        let wide = Trim { start: TimeSpan::ZERO, end: TimeSpan::from_secs(60) };
        assert_eq!(Clip::open(&path, Some(wide)).unwrap().frames(), test_support::FRAMES);
        let backwards = Trim { start: frames(50), end: frames(10) };
        assert!(matches!(Clip::open(&path, Some(backwards)), Err(ExportError::Picture(_))));
    }

    #[test]
    fn a_missing_input_track_is_refused_with_its_reason() {
        let dir = TempDir::new("export-source-refused");
        assert!(matches!(
            Input::open(&dir.join("none.mp4"), (TimeSpan::ZERO, TimeSpan::from_secs(1))),
            Err(ExportError::NoInput)
        ));
    }

    #[test]
    fn the_input_span_reaches_back_as_far_as_the_models_read() {
        let dir = TempDir::new("export-source-input");
        let video = dir.join("clip.mp4");
        std::fs::write(input_path(&video), bsp_input::synthetic::file(70, 7)).unwrap();
        let mut input = Input::open(&video, (TimeSpan::ZERO, TimeSpan::from_secs(65))).unwrap();
        assert!(input.overview.has_mouse && input.overview.has_keys);
        assert_eq!(input.track_ms(TimeSpan::from_millis(40)), input.lead_ms + 40);
        let whole = bsp_input::synthetic::track(70, 7);
        for at_ms in [5_000, 20_000, 34_990, 35_010, 64_000, 6_000] {
            let span = input.track_at(at_ms).unwrap();
            assert!(
                span.start_ms <= at_ms.saturating_sub(HISTORY_MS),
                "{at_ms}: {}",
                span.start_ms
            );
            assert!(span.end_ms > at_ms, "{at_ms}: ends at {}", span.end_ms);
            assert_eq!(span.mouse_state(at_ms), whole.mouse_state(at_ms), "the mouse at {at_ms}");
            assert_eq!(span.key_state(at_ms), whole.key_state(at_ms), "the keys at {at_ms}");
        }
    }
}
