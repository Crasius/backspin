//! Lossless, frame-exact trims (rule `ui`, Player and editor): the new file starts at
//! the keyframe at or before the in frame, its video edit starts presentation exactly at the in
//! frame and ends after the out frame (no B-frames, so any frame can end a stream). A clip that itself
//! starts in the middle of a frame shows the rest of it, and so does a cut from there. Every kept
//! audio track gets the samples that cover the same span plus one AAC frame of decoder pre-roll
//! before it, and an edit cut to the same span. Nothing is decoded or re-encoded.
//!
//! Times are presentation offsets from the source's first presented frame (a sidecar's
//! [`bsp_model::clip::Trim`]), so a trimmed clip trims again correctly. The source may be a clip
//! or a fragmented recording; the result is always a fast-start MP4. Writing the new sidecar is
//! the caller's job.
//!
//! **Reads.** The samples of a part lie close together, and one read per sample was some 18,000 of
//! them for 400 MB. Each written track reads its source through a window of its own ([`Ahead`]):
//! the new file asks for half a second of the video and then of each sound, and where these begin
//! elsewhere in the source than in the new file, the sound lies some MB behind what was read of the
//! video already. One window for all would be read anew at every turn.

use std::fs::File;
use std::path::Path;

use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use crate::error::{MediaError, Result};
use crate::read::{Mp4File, SampleInfo, Track};
use crate::track::MediaTime;
use crate::write::{SampleMeta, SampleSource, TrackInput, Window, write_mp4};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimReport {
    /// Whether presentation starts exactly at the in frame; always, through the edit list.
    pub exact_start: bool,
    /// How much of the source's start is gone: when the in frame shows there. The in point lies
    /// anywhere inside that frame.
    pub from: TimeSpan,
    /// The decoded but hidden frames from the keyframe to the in frame.
    pub hidden_lead_in: TimeSpan,
    /// The presented duration, in frame to the end of the out frame.
    pub duration: TimeSpan,
    /// Presented frames, in to out inclusive.
    pub frames: usize,
    /// Video samples written (the hidden lead-in included).
    pub video_samples: usize,
    /// Samples written per source audio track; 0 for a dropped track or one without sound in
    /// the span.
    pub audio_samples: Vec<usize>,
    pub bytes: ByteSize,
}

/// Trims `src` to the frames presented at `in_at` through `out_at` into `dst`. `keep_audio`
/// holds one flag per audio track of `src`, in file order.
pub fn trim(
    src: &Path,
    dst: &Path,
    in_at: TimeSpan,
    out_at: TimeSpan,
    keep_audio: &[bool],
) -> Result<TrimReport> {
    Trimmer::open(src)?.cut(dst, in_at, out_at, keep_audio)
}

/// One source opened for several trims. Opening a fragmented recording walks every fragment's
/// header, so cutting many parts of one recording opens it once, and looks for the end of its
/// tracks once.
pub struct Trimmer {
    file: Mp4File,
    /// What each track presents ([`Track::presented_range`]).
    presented: Vec<(i64, i64)>,
    /// [`AHEAD`]; a test takes less.
    ahead: [u64; 2],
}

impl Trimmer {
    pub fn open(src: &Path) -> Result<Self> {
        Ok(Self::of(Mp4File::open(src)?))
    }

    /// The source `file`, open already, which lay at `path`.
    pub fn of_file(file: File, path: &Path) -> Result<Self> {
        Ok(Self::of(Mp4File::of_file(file, path)?))
    }

    fn of(file: Mp4File) -> Self {
        let presented = file.tracks().iter().map(Track::presented_range).collect();
        Self { file, presented, ahead: AHEAD }
    }

    /// The source's sound tracks, as many as a cut's `keep_audio` holds flags.
    pub fn audio_tracks(&self) -> usize {
        self.file.audio_tracks().count()
    }

    /// [`trim`] of the open source.
    pub fn cut(
        &self,
        dst: &Path,
        in_at: TimeSpan,
        out_at: TimeSpan,
        keep_audio: &[bool],
    ) -> Result<TrimReport> {
        cut(self, dst, in_at, out_at, keep_audio)
    }

    fn presented(&self, track: usize) -> (i64, i64) {
        self.presented.get(track).copied().unwrap_or_default()
    }
}

fn cut(
    trimmer: &Trimmer,
    dst: &Path,
    in_at: TimeSpan,
    out_at: TimeSpan,
    keep_audio: &[bool],
) -> Result<TrimReport> {
    let (file, [video_ahead, sound_ahead]) = (&trimmer.file, trimmer.ahead);
    let video_index = file.video_track().ok_or(MediaError::NoVideo)?;
    let video = file.track(video_index).ok_or(MediaError::NoVideo)?;
    let audio: Vec<usize> = file.audio_tracks().collect();
    if keep_audio.len() != audio.len() {
        return Err(MediaError::InvalidInput("keep_audio needs one flag per audio track"));
    }
    if out_at < in_at {
        return Err(MediaError::InvalidInput("the out point lies before the in point"));
    }
    if video.is_reordered() {
        return Err(MediaError::Unsupported(
            "a cut of frames that are not stored as they are shown",
        ));
    }
    let (presented_start, presented_end) = trimmer.presented(video_index);
    let span = VideoSpan::find(video, presented_start, in_at, out_at)?;
    let shift = video.shift();
    let samples =
        video.samples.get(span.key..=span.out).ok_or(MediaError::Malformed("video samples"))?;
    let in_sample = video.samples.get(span.input).ok_or(MediaError::Malformed("video samples"))?;
    let out_sample = video.samples.get(span.out).ok_or(MediaError::Malformed("video samples"))?;
    let out_end = (out_sample.pts + i64::from(out_sample.duration)).min(presented_end);
    let ts = video.timescale();
    let in_start = in_sample.pts.max(presented_start);
    let window = Window {
        start: MediaTime::new(in_start + shift, ts),
        end: MediaTime::new(out_end + shift, ts),
    };

    let mut inputs = vec![TrackInput {
        spec: &video.spec,
        samples: metas(samples, shift),
        content_start: presented_start + shift,
        content_end: presented_end + shift,
    }];
    let mut windows = vec![Ahead::of((video_index, span.key), samples, video_ahead)];
    let mut audio_slots = Vec::with_capacity(audio.len());
    for (&index, keep) in audio.iter().zip(keep_audio) {
        let track = file.track(index).ok_or(MediaError::Malformed("audio track"))?;
        let presented = trimmer.presented(index);
        let range = if *keep { audio_range(track, presented, window) } else { None };
        audio_slots.push(range.map(|_| inputs.len()));
        if let Some((first, last)) = range {
            let shift = track.shift();
            let (start, end) = presented;
            let samples =
                track.samples.get(first..=last).ok_or(MediaError::Malformed("audio samples"))?;
            inputs.push(TrackInput {
                spec: &track.spec,
                samples: metas(samples, shift),
                content_start: start + shift,
                content_end: end + shift,
            });
            windows.push(Ahead::of((index, first), samples, sound_ahead));
        }
    }
    let mut source = FileSource { file, windows };
    let summary = write_mp4(dst, &inputs, Some(window), None, &mut source)?;
    let written =
        |slot: Option<usize>| slot.and_then(|s| summary.tracks.get(s)).map_or(0, |t| t.samples);
    Ok(TrimReport {
        exact_start: true,
        from: video.presentation_time(in_start),
        hidden_lead_in: video.spec.span(in_start - samples.first().map_or(in_start, |s| s.pts)),
        duration: summary.duration,
        frames: span.out - span.input + 1,
        video_samples: written(Some(0)),
        audio_samples: audio_slots.into_iter().map(written).collect(),
        bytes: summary.bytes,
    })
}

/// The video samples of a trim: the keyframe, the in frame and the out frame.
struct VideoSpan {
    key: usize,
    input: usize,
    out: usize,
}

impl VideoSpan {
    fn find(video: &Track, start: i64, in_at: TimeSpan, out_at: TimeSpan) -> Result<Self> {
        let shown = video.presented_samples().ok_or(MediaError::Malformed("no presented video"))?;
        let (first, last) = shown.into_inner();
        let frame_at = |at: TimeSpan| {
            video.sample_at(video.media_pts_at(at).max(start)).unwrap_or(first).clamp(first, last)
        };
        let input = frame_at(in_at);
        let out = frame_at(out_at);
        let key = video
            .keyframe_at_or_before(input)
            .ok_or(MediaError::Malformed("no keyframe before the in point"))?;
        Ok(Self { key, input, out })
    }
}

/// The first and last audio sample covering `window` (plus one frame of pre-roll), `None` when
/// the track, which presents `start` to `end`, has nothing inside it.
fn audio_range(track: &Track, (start, end): (i64, i64), window: Window) -> Option<(usize, usize)> {
    let ts = track.timescale();
    let shift = track.shift();
    let low = (window.start.rescale_floor(ts) - shift).max(start);
    let high = (window.end.rescale_ceil(ts) - shift).min(end);
    if high <= low {
        return None;
    }
    let first = track.sample_at(low).unwrap_or(0).saturating_sub(1);
    let last = track.sample_at(high - 1)?;
    Some((first, last.max(first)))
}

/// Sample metas on the presentation timeline (media pts plus the track's shift).
fn metas(samples: &[SampleInfo], shift: i64) -> Vec<SampleMeta> {
    samples
        .iter()
        .map(|s| SampleMeta {
            size: s.size,
            pts: s.pts + shift,
            duration: s.duration,
            keyframe: s.keyframe,
        })
        .collect()
}

/// What one read takes of the video, as much as one write does, and of a sound, more than half a
/// second of it, which lies in one piece.
const AHEAD: [u64; 2] = [4 << 20, 64 << 10];

/// The bytes of one written track, read ahead (module doc, Reads).
struct Ahead {
    /// The source's track, and the sample of it the new one begins with.
    track: usize,
    first: usize,
    /// Where the last byte lies that the new track takes.
    end: u64,
    most: u64,
    at: u64,
    bytes: Vec<u8>,
}

impl Ahead {
    fn of((track, first): (usize, usize), samples: &[SampleInfo], most: u64) -> Self {
        let end = samples.iter().map(|own| own.offset.saturating_add(own.size.into()));
        let end = end.max().unwrap_or(0);
        Self { track, first, end, most, at: 0, bytes: Vec::new() }
    }

    /// Where `sample` lies in what is read, if it does.
    fn place(&self, sample: SampleInfo) -> Option<std::ops::Range<usize>> {
        let from = usize::try_from(sample.offset.checked_sub(self.at)?).ok()?;
        let to = from.checked_add(usize::try_from(sample.size).ok()?)?;
        (to <= self.bytes.len()).then_some(from..to)
    }
}

/// Copies sample bytes from the source file, one window per written track.
struct FileSource<'a> {
    file: &'a Mp4File,
    windows: Vec<Ahead>,
}

impl SampleSource for FileSource<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> Result<&[u8]> {
        let own = self.windows.get_mut(track).ok_or(MediaError::InvalidInput("track"))?;
        let samples = self.file.samples(own.track);
        let sample =
            *samples.get(own.first + sample).ok_or(MediaError::InvalidInput("sample index"))?;
        if own.place(sample).is_none() {
            let len = own.end.saturating_sub(sample.offset).min(own.most).max(sample.size.into());
            let len = usize::try_from(len).map_err(|_| MediaError::TooLarge("sample"))?;
            // A read that fails leaves nothing that could be taken for the sample.
            own.bytes.clear();
            own.bytes.resize(len, 0);
            own.at = sample.offset;
            let read = self.file.read_at(own.track, sample.offset, &mut own.bytes);
            read.inspect_err(|_| own.bytes.clear())?;
        }
        let place = own.place(sample).ok_or(MediaError::Malformed("sample"))?;
        own.bytes.get(place).ok_or(MediaError::Malformed("sample"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bsp_model::clip::AudioTrackKind;
    use bsp_testkit::cpu::{check_in, mark, report};

    use super::*;
    use crate::read::CountingSource;
    use crate::test_support::{TempDir, fixture, write_clip};
    use crate::track::Sample;
    use crate::write::{ClipTrack, ClipWriter};

    /// The halves of a second of the part begin elsewhere in the source than its own, and so does
    /// each sound. The part is the one that a read per sample makes, whatever a read takes.
    #[test]
    fn a_part_is_copied_byte_for_byte_with_a_read_per_window() {
        let dir = TempDir::new("trim-windows");
        let clip = dir.join("clip.mp4");
        write_clip(&clip, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
        let (from, to) = (TimeSpan::from_millis(700), TimeSpan::from_millis(2_300));
        let cut = |ahead: [u64; 2]| {
            let source = CountingSource::new(fs::read(&clip).unwrap(), "source");
            let log = source.log();
            let file = Mp4File::from_source(Box::new(source)).unwrap();
            let trimmer = Trimmer { ahead, ..Trimmer::of(file) };
            log.clear();
            let part = dir.join(&format!("part {ahead:?}.mp4"));
            let report = trimmer.cut(&part, from, to, &[true, true]).unwrap();
            let samples = report.video_samples + report.audio_samples.iter().sum::<usize>();
            (fs::read(part).unwrap(), log.count(), samples)
        };
        let (one_by_one, reads, samples) = cut([0, 0]);
        assert_eq!(reads, samples);
        // Windows that end inside a half second, and inside a sample.
        let (part, reads, _) = cut([10_007, 1_003]);
        assert!(part == one_by_one && reads < samples, "{reads} reads for {samples} samples");
        let (part, reads, _) = cut(AHEAD);
        assert!(part == one_by_one && reads <= 6, "{reads} reads for {samples} samples");
    }

    /// Twenty parts of a recording of a minute at 48 Mbit/s, 144 frames a second and two sounds: a
    /// read per sample as before, then the windows. The recording lies in the system's cache for
    /// both.
    #[test]
    #[ignore = "measure: a recording split into twenty parts"]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss,
        reason = "small numbers of a measurement"
    )]
    fn measure_a_split_of_twenty_parts() {
        const FPS: usize = 144;
        const SECONDS: usize = 60;
        let dir = TempDir::new("trim-measure");
        let source = dir.join("recording.mp4");
        let fx = fixture();
        // The header says 30 frames a second; the ticks of each sample say what is played.
        let ticks = fx.frame_ticks() * 30 / FPS as i64;
        let frame = vec![0x5a_u8; 48_000_000 / 8 / FPS];
        let video: Vec<Sample<'_>> = (0..FPS * SECONDS)
            .map(|i| Sample {
                data: &frame,
                pts: i as i64 * ticks,
                duration: ticks as u32,
                keyframe: i % FPS == 0,
            })
            .collect();
        let sound = vec![0x33_u8; 480];
        let audio: Vec<Sample<'_>> = (0..SECONDS * 48_000 / 1024)
            .map(|i| Sample { data: &sound, pts: i as i64 * 1024, duration: 1024, keyframe: true })
            .collect();
        let (game, own) =
            (fx.audio_track(AudioTrackKind::Game), fx.audio_track(AudioTrackKind::Microphone));
        let tracks = [
            ClipTrack { spec: &fx.video, samples: &video },
            ClipTrack { spec: &game, samples: &audio },
            ClipTrack { spec: &own, samples: &audio },
        ];
        ClipWriter { tracks: &tracks, window: None, created: None }.write(&source).unwrap();
        let ways = [("a read per sample", [0, 0]), ("windows", AHEAD)];
        for (what, ahead) in ways.into_iter().chain(ways) {
            let began = mark().unwrap();
            check_in(None);
            let trimmer = Trimmer { ahead, ..Trimmer::open(&source).unwrap() };
            let mut bytes = 0;
            for at in 0..20 {
                let from = TimeSpan::from_millis(at * 2_900 + 300);
                let part = dir.join(&format!("{at}.mp4"));
                let to = from + TimeSpan::from_millis(2_500);
                bytes += trimmer.cut(&part, from, to, &[true, true]).unwrap().bytes.as_bytes();
            }
            let ended = mark().unwrap();
            check_in(None);
            println!("{what}: {} MB; {}", bytes / 1_000_000, report(&began, &ended));
        }
    }
}
