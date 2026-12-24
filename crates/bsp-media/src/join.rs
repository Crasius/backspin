//! Several parts of clips one after another in one new file, without decoding or encoding
//! ([`join`]).
//!
//! - **Whole pictures only.** The reader and every player take one edit per track, so a part
//!   cannot hide a lead-in as a trim does: it starts at the keyframe at or before its start (the
//!   recorder writes one a second) and ends after the frame shown at its end.
//! - **One track, one configuration.** The video tracks of all sources must be equal in size,
//!   rate and codec configuration ([`MediaError::Unsupported`] otherwise). The sound tracks are
//!   paired by their place; the first one that differs between two sources ends the list.
//! - **The sound stays in step.** AAC frames do not end where pictures do. They run on without a
//!   gap, each the source's frame nearest to its time, so the sound is off by half an AAC frame
//!   (11 ms at 48 kHz) at most and never drifts from part to part.

use std::path::Path;

use bsp_model::time::TimeSpan;

use crate::error::{MediaError, Result};
use crate::read::{Mp4File, SampleInfo, Track};
use crate::track::{MediaTime, TrackSpec};
use crate::write::{ClipSummary, SampleMeta, SampleSource, TrackInput, Window, write_mp4};

/// The part `start` to `end` of the file at `file`, offsets from its first presented frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    pub file: &'a Path,
    pub start: TimeSpan,
    pub end: TimeSpan,
}

/// Where a part went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The first frame kept, as an offset in the source (module doc, Whole pictures only).
    pub from: TimeSpan,
    /// The end of the last frame kept, as an offset in the source.
    pub to: TimeSpan,
    /// When the part starts in the new file.
    pub at: TimeSpan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinReport {
    pub summary: ClipSummary,
    /// One per part, in their order.
    pub parts: Vec<Placed>,
    /// The sound tracks written: the sources' first ones.
    pub audio_tracks: usize,
}

/// Writes `parts` one after another into `dst`; `progress` hears the bytes read and their total.
pub fn join(
    parts: &[Part<'_>],
    dst: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<JoinReport> {
    let mut files: Vec<(&Path, Mp4File)> = Vec::new();
    for part in parts {
        if files.iter().all(|(path, _)| *path != part.file) {
            files.push((part.file, Mp4File::open(part.file)?));
        }
    }
    let (_, first) = files.first().ok_or(MediaError::InvalidInput("no parts"))?;
    let (_, video) = picture(first)?;
    for (_, file) in &files {
        if picture(file)?.1.spec != video.spec {
            return Err(MediaError::Unsupported("clips of different pictures"));
        }
    }
    let audio_tracks = shared_sound(&files);
    let sound = first.audio_tracks().take(audio_tracks);
    let specs: Vec<&TrackSpec> = std::iter::once(&video.spec)
        .chain(sound.filter_map(|index| first.track(index)).map(|track| &track.spec))
        .collect();
    let mut lists: Vec<List> = specs.iter().map(|_| List::default()).collect();
    let (pictures, sounds) = lists.split_first_mut().ok_or(MediaError::NoVideo)?;
    let mut placed = Vec::with_capacity(parts.len());
    for part in parts {
        let number = files.iter().position(|(path, _)| *path == part.file);
        let number = number.ok_or(MediaError::InvalidInput("no parts"))?;
        let (_, file) = files.get(number).ok_or(MediaError::InvalidInput("no parts"))?;
        let at = pictures.end;
        let (from, to) = pictures.add_pictures((number, file), part)?;
        let ts = video.timescale();
        for (index, list) in file.audio_tracks().zip(sounds.iter_mut()) {
            let track = file.track(index).ok_or(MediaError::Malformed("audio track"))?;
            let (at, end) = (MediaTime::new(at, ts), MediaTime::new(pictures.end, ts));
            list.add_sound((number, index, track), from, (at, end));
        }
        placed.push(Placed {
            from: from.as_span(),
            to: to.as_span(),
            at: MediaTime::new(at, ts).as_span(),
        });
    }
    let window = Window {
        start: MediaTime::new(0, video.timescale()),
        end: MediaTime::new(pictures.end, video.timescale()),
    };
    // A track none of whose parts has sound is left out.
    let kept: Vec<(&TrackSpec, List)> =
        specs.into_iter().zip(lists).filter(|(_, list)| !list.metas.is_empty()).collect();
    let inputs: Vec<TrackInput<'_>> = kept
        .iter()
        .map(|(spec, list)| TrackInput {
            spec,
            samples: list.metas.clone(),
            content_start: 0,
            content_end: i64::MAX,
        })
        .collect();
    let sizes = kept.iter().flat_map(|(_, list)| &list.metas).map(|meta| u64::from(meta.size));
    let total = sizes.sum();
    let origins = kept.iter().map(|(_, list)| list.origins.as_slice()).collect();
    let mut source = Sources { files: &files, origins, buf: Vec::new(), done: 0, total, progress };
    let summary = write_mp4(dst, &inputs, Some(window), None, &mut source)?;
    Ok(JoinReport { summary, parts: placed, audio_tracks: kept.len() - 1 })
}

/// The video track of `file` and its place.
fn picture(file: &Mp4File) -> Result<(usize, &Track)> {
    let index = file.video_track().ok_or(MediaError::NoVideo)?;
    Ok((index, file.track(index).ok_or(MediaError::NoVideo)?))
}

/// How many of the first sound tracks are the same in every file (module doc).
fn shared_sound(files: &[(&Path, Mp4File)]) -> usize {
    let nth = |file: &Mp4File, place: usize| {
        let index = file.audio_tracks().nth(place)?;
        let sound = file.track(index)?.spec.as_audio()?;
        Some((sound.kind, sound.asc.clone()))
    };
    let is_shared = |place: &usize| {
        let mut all = files.iter().map(|(_, file)| nth(file, *place));
        let first = all.next().flatten();
        first.is_some() && all.all(|other| other == first)
    };
    let most = files.first().map_or(0, |(_, file)| file.audio_tracks().count());
    (0..most).take_while(is_shared).count()
}

/// One track of the new file as it grows.
#[derive(Default)]
struct List {
    metas: Vec<SampleMeta>,
    /// Where each sample's bytes are: the file, its track and the sample there.
    origins: Vec<(usize, usize, usize)>,
    /// The tick after the last sample.
    end: i64,
}

impl List {
    fn push(&mut self, sample: &SampleInfo, origin: (usize, usize, usize)) {
        let SampleInfo { size, duration, keyframe, .. } = *sample;
        self.metas.push(SampleMeta { size, pts: self.end, duration, keyframe });
        self.origins.push(origin);
        self.end += i64::from(duration);
    }

    /// Adds the pictures of `part` from a whole one on; when they start and end in the source.
    fn add_pictures(
        &mut self,
        (number, file): (usize, &Mp4File),
        part: &Part<'_>,
    ) -> Result<(MediaTime, MediaTime)> {
        let nothing = || MediaError::InvalidInput("a part without pictures");
        let (index, track) = picture(file)?;
        let (start, end) = track.presented_range();
        let shown = |at: TimeSpan| track.sample_at(track.media_pts_at(at).clamp(start, end - 1));
        let (first, last) = (shown(part.start), shown(part.end));
        let (first, last) = (first.ok_or_else(nothing)?, last.ok_or_else(nothing)?);
        // A trimmed clip hides the pictures before its start: then from the next whole one.
        let is_shown = |at: &usize| track.samples.get(*at).is_some_and(|s| s.pts >= start);
        let is_whole = |at: &usize| track.samples.get(*at).is_some_and(|s| s.keyframe);
        let key = track.keyframe_at_or_before(first).filter(is_shown);
        let key = key.or_else(|| (first..=last).find(|at| is_whole(at) && is_shown(at)));
        let key = key.ok_or_else(nothing)?;
        let samples = track.samples.get(key..=last).ok_or_else(nothing)?;
        for (at, sample) in (key..).zip(samples) {
            self.push(sample, (number, index, at));
        }
        let (from, to) = samples.first().zip(samples.last()).ok_or_else(nothing)?;
        let (shift, ts) = (track.shift(), track.timescale());
        let to = to.pts + i64::from(to.duration) + shift;
        Ok((MediaTime::new(from.pts + shift, ts), MediaTime::new(to, ts)))
    }

    /// Adds the sound that plays from `from` in the source, for the span `at` to `end` of the new
    /// file (module doc, The sound stays in step).
    fn add_sound(
        &mut self,
        (number, index, track): (usize, usize, &Track),
        from: MediaTime,
        (at, end): (MediaTime, MediaTime),
    ) {
        let Some(frame) = track.samples.first().map(|sample| i64::from(sample.duration)) else {
            return;
        };
        let ts = track.timescale();
        // Source ticks minus the new file's.
        let away = from.rescale(ts) - track.shift() - at.rescale(ts);
        if self.metas.is_empty() && at.value == 0 {
            // The frame the decoder needs before the first it plays.
            self.end = -frame;
        }
        while self.end + frame / 2 < end.rescale(ts) {
            let wanted = self.end + away + frame / 2;
            let found = track.sample_at(wanted);
            let found = found.and_then(|at| Some((at, track.samples.get(at)?)));
            match found.filter(|(_, s)| wanted < s.pts + i64::from(s.duration)) {
                Some((sample, info)) => self.push(info, (number, index, sample)),
                // No sound there: the track is silent for one frame.
                None => self.end += frame.max(1),
            }
        }
    }
}

/// Lends the samples from the files they come from.
struct Sources<'a> {
    files: &'a [(&'a Path, Mp4File)],
    origins: Vec<&'a [(usize, usize, usize)]>,
    buf: Vec<u8>,
    done: u64,
    total: u64,
    progress: &'a mut dyn FnMut(u64, u64),
}

impl SampleSource for Sources<'_> {
    fn bytes(&mut self, track: usize, sample: usize) -> Result<&[u8]> {
        let origin = self.origins.get(track).and_then(|track| track.get(sample));
        let (number, index, at) = *origin.ok_or(MediaError::InvalidInput("sample index"))?;
        let (_, file) = self.files.get(number).ok_or(MediaError::InvalidInput("sample index"))?;
        file.read_sample(index, at, &mut self.buf)?;
        self.done += self.buf.len() as u64;
        (self.progress)(self.done, self.total);
        Ok(&self.buf)
    }
}
