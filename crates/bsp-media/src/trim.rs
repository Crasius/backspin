//! Lossless, frame-exact trims (rule `ui`, Player and editor): the new file starts at
//! the keyframe at or before the in frame, its video edit starts presentation exactly at the in
//! frame and ends after the out frame (no B-frames, so any frame can end a stream). Every kept
//! audio track gets the samples that cover the same span plus one AAC frame of decoder pre-roll
//! before it, and an edit cut to the same span. Nothing is decoded or re-encoded.
//!
//! Times are presentation offsets from the source's first presented frame (a sidecar's
//! [`bsp_model::clip::Trim`]), so a trimmed clip trims again correctly. The source may be a clip
//! or a fragmented recording; the result is always a fast-start MP4. Writing the new sidecar is
//! the caller's job.

use std::path::Path;

use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use crate::error::{MediaError, Result};
use crate::read::{Mp4File, Track};
use crate::track::MediaTime;
use crate::write::{SampleMeta, SampleSource, TrackInput, Window, write_mp4};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimReport {
    /// Whether presentation starts exactly at the in frame; always, through the edit list.
    pub exact_start: bool,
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
/// header, so cutting many parts of one recording opens it once.
pub struct Trimmer {
    file: Mp4File,
}

impl Trimmer {
    pub fn open(src: &Path) -> Result<Self> {
        Ok(Self { file: Mp4File::open(src)? })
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
        cut(&self.file, dst, in_at, out_at, keep_audio)
    }
}

fn cut(
    file: &Mp4File,
    dst: &Path,
    in_at: TimeSpan,
    out_at: TimeSpan,
    keep_audio: &[bool],
) -> Result<TrimReport> {
    let video_index = file.video_track().ok_or(MediaError::NoVideo)?;
    let video = file.track(video_index).ok_or(MediaError::NoVideo)?;
    let audio: Vec<usize> = file.audio_tracks().collect();
    if keep_audio.len() != audio.len() {
        return Err(MediaError::InvalidInput("keep_audio needs one flag per audio track"));
    }
    if out_at < in_at {
        return Err(MediaError::InvalidInput("the out point lies before the in point"));
    }
    let span = VideoSpan::find(video, in_at, out_at)?;
    let shift = video.shift();
    let samples =
        video.samples.get(span.key..=span.out).ok_or(MediaError::Malformed("video samples"))?;
    let in_sample = video.samples.get(span.input).ok_or(MediaError::Malformed("video samples"))?;
    let out_sample = video.samples.get(span.out).ok_or(MediaError::Malformed("video samples"))?;
    let (presented_start, presented_end) = video.presented_range();
    let out_end = (out_sample.pts + i64::from(out_sample.duration)).min(presented_end);
    let ts = video.timescale();
    let window = Window {
        start: MediaTime::new(in_sample.pts + shift, ts),
        end: MediaTime::new(out_end + shift, ts),
    };

    let mut inputs = vec![TrackInput {
        spec: &video.spec,
        samples: metas(samples, shift),
        content_start: presented_start + shift,
        content_end: presented_end + shift,
    }];
    let mut ranges = vec![(video_index, span.key)];
    let mut audio_slots = Vec::with_capacity(audio.len());
    for (&index, keep) in audio.iter().zip(keep_audio) {
        let track = file.track(index).ok_or(MediaError::Malformed("audio track"))?;
        let range = if *keep { audio_range(track, window) } else { None };
        audio_slots.push(range.map(|_| inputs.len()));
        if let Some((first, last)) = range {
            let shift = track.shift();
            let (start, end) = track.presented_range();
            let samples =
                track.samples.get(first..=last).ok_or(MediaError::Malformed("audio samples"))?;
            inputs.push(TrackInput {
                spec: &track.spec,
                samples: metas(samples, shift),
                content_start: start + shift,
                content_end: end + shift,
            });
            ranges.push((index, first));
        }
    }
    let mut source = FileSource { file, ranges: &ranges, buf: Vec::new() };
    let summary = write_mp4(dst, &inputs, Some(window), None, &mut source)?;
    let written =
        |slot: Option<usize>| slot.and_then(|s| summary.tracks.get(s)).map_or(0, |t| t.samples);
    Ok(TrimReport {
        exact_start: true,
        hidden_lead_in: video
            .spec
            .span(in_sample.pts - samples.first().map_or(in_sample.pts, |s| s.pts)),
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
    fn find(video: &Track, in_at: TimeSpan, out_at: TimeSpan) -> Result<Self> {
        let (start, end) = video.presented_range();
        let first = video.sample_at(start).ok_or(MediaError::Malformed("no presented video"))?;
        let last = video.sample_at(end - 1).ok_or(MediaError::Malformed("no presented video"))?;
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
/// the track presents nothing inside it.
fn audio_range(track: &Track, window: Window) -> Option<(usize, usize)> {
    let ts = track.timescale();
    let shift = track.shift();
    let (start, end) = track.presented_range();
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
fn metas(samples: &[crate::read::SampleInfo], shift: i64) -> Vec<SampleMeta> {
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

/// Copies sample bytes from the source file; `ranges` maps each written track to its source
/// track and first sample.
struct FileSource<'a> {
    file: &'a Mp4File,
    ranges: &'a [(usize, usize)],
    buf: Vec<u8>,
}

impl SampleSource for FileSource<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> Result<&[u8]> {
        let (source, first) = *self.ranges.get(track).ok_or(MediaError::InvalidInput("track"))?;
        self.file.read_sample(source, first + sample, &mut self.buf)?;
        Ok(&self.buf)
    }
}
