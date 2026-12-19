//! The core of the moov-first writer, shared by [`super::ClipWriter`] (samples in memory),
//! [`super::SourcedClip`] (samples lent by a [`SampleSource`], the replay ring's snapshots) and
//! trim (samples copied from the source file): plan the edits and the chunk interleave, build
//! `moov` with the final chunk offsets, then stream `mdat`.
//!
//! - Fast start: `moov` precedes `mdat`. Its size does not depend on the offset values (`co64`
//!   entries are always 8 bytes), so it is built once with base 0 to learn its length and once
//!   more with the real base.
//! - Interleave: each track's samples are cut into chunks of half-second slots on the common
//!   timeline and written slot by slot, so a player reading front to back finds audio and video
//!   of the same moment close together.
//! - Atomic: the file is written as `<name>.part`, synced and renamed, so the library never sees
//!   a half-written clip.
//! - Past the system cache: its length is known before the first byte, so it goes out through
//!   [`DirectFile`] in large aligned writes with one copy of each byte.

use std::fs;
use std::path::{Path, PathBuf};

use bsp_model::time::WallTime;
use bsp_model::units::ByteSize;

use crate::boxes::{BoxBuf, MP4_EPOCH_OFFSET_SECS};
use crate::edit::{Edit, EditInput, plan};
use crate::error::{MediaError, Result};
use crate::track::{MediaTime, TrackSpec};
use crate::write::clip::{ClipSummary, TrackSummary, Window};
use crate::write::direct::DirectFile;
use crate::write::moov::{MovieHeader, SampleTables, TrackBox, write_ftyp, write_moov};
use crate::write::{check_track_mix, sample_duration};

/// Chunks hold up to half a second of one track.
const SLOTS_PER_SEC: i128 = 2;

/// One sample as the writer needs it: its size and timing; the bytes come from a [`SampleSource`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleMeta {
    /// The bytes the file stores for it (AV1 without temporal delimiters).
    pub size: u32,
    /// Presentation time in track ticks, as in [`crate::Sample`].
    pub pts: i64,
    /// Ticks until the next sample; used only for a track's last sample, as in [`crate::Sample`].
    pub duration: u32,
    pub keyframe: bool,
}

pub(crate) struct TrackInput<'a> {
    pub spec: &'a TrackSpec,
    pub samples: Vec<SampleMeta>,
    /// The first tick that may be presented (module `edit`).
    pub content_start: i64,
    /// The tick where presentation must end at the latest (a trimmed source's own edit end);
    /// `i64::MAX` for none.
    pub content_end: i64,
}

/// Lends the bytes of the samples a writer stores, one at a time.
pub trait SampleSource {
    /// The bytes of sample `sample` of track `track` (indices into the writer's tracks and their
    /// samples): exactly the `size` of its meta. The writer asks in file order: half-second
    /// slots of the common timeline, track by track inside a slot, samples in decode order.
    fn bytes(&mut self, track: usize, sample: usize) -> Result<&[u8]>;
}

struct Chunk {
    track: usize,
    first: usize,
    count: u32,
}

pub(crate) fn write_mp4(
    path: &Path,
    inputs: &[TrackInput<'_>],
    window: Option<Window>,
    created: Option<WallTime>,
    source: &mut dyn SampleSource,
) -> Result<ClipSummary> {
    check_track_mix(inputs.iter().map(|t| t.spec))?;
    let durations = inputs.iter().map(|t| durations(t)).collect::<Result<Vec<_>>>()?;
    let window = window.map_or_else(|| default_window(inputs, &durations), Ok)?;
    let movie_timescale = inputs
        .iter()
        .find(|t| t.spec.is_video())
        .or(inputs.first())
        .map_or(1, |t| t.spec.timescale());
    let mut edits = Vec::with_capacity(inputs.len());
    for (input, durations) in inputs.iter().zip(&durations) {
        let edit = plan_track(input, durations, window, movie_timescale);
        if edit.is_none() && input.spec.is_video() {
            return Err(MediaError::InvalidInput("the video has no frame inside the window"));
        }
        edits.push(edit);
    }
    let written: Vec<usize> =
        (0..inputs.len()).filter(|i| edits.get(*i).is_some_and(Option::is_some)).collect();
    let chunks = plan_chunks(inputs, &written);
    let created = created.map_or(0, |w| {
        u64::try_from(w.as_unix_millis() / 1000 + MP4_EPOCH_OFFSET_SECS).unwrap_or(0)
    });
    let movie_duration = edits.iter().flatten().map(|e| e.empty + e.duration).max().unwrap_or(0);
    let movie = MovieHeader { timescale: movie_timescale, duration: movie_duration, created };
    let layout =
        Layout { inputs, durations: &durations, edits: &edits, written: &written, chunks: &chunks };
    let payload: u64 = written
        .iter()
        .filter_map(|i| inputs.get(*i))
        .flat_map(|t| &t.samples)
        .map(|s| u64::from(s.size))
        .sum();
    let mdat_header: u64 = if payload + 8 > u64::from(u32::MAX) { 16 } else { 8 };
    let mut head = BoxBuf::new();
    write_ftyp(&mut head)?;
    layout.moov(&mut head, &movie, 0)?;
    let base = u64::try_from(head.len()).unwrap_or(u64::MAX) + mdat_header;
    head.clear();
    write_ftyp(&mut head)?;
    layout.moov(&mut head, &movie, base)?;
    let contents = Contents { head: head.as_slice(), payload, mdat_header, chunks: &chunks };
    let bytes = write_file(path, &contents, source)?;
    let tracks = edits
        .iter()
        .zip(inputs)
        .map(|(edit, input)| TrackSummary {
            samples: if edit.is_some() { input.samples.len() } else { 0 },
            edit: edit.unwrap_or(Edit::IDENTITY),
        })
        .collect();
    let duration =
        MediaTime::new(i64::try_from(movie_duration).unwrap_or(i64::MAX), movie_timescale)
            .as_span();
    Ok(ClipSummary { duration, bytes: ByteSize::from_bytes(bytes), tracks })
}

/// Per-sample durations from the pts gaps (the last sample keeps its own).
fn durations(input: &TrackInput<'_>) -> Result<Vec<u32>> {
    let samples = &input.samples;
    if samples.is_empty() {
        return Err(MediaError::InvalidInput("a track without samples"));
    }
    if input.spec.is_video() && !samples.first().is_some_and(|s| s.keyframe) {
        return Err(MediaError::InvalidInput("the video must start on a keyframe"));
    }
    let mut out = Vec::with_capacity(samples.len());
    for (i, sample) in samples.iter().enumerate() {
        if sample.size == 0 {
            return Err(MediaError::InvalidInput("an empty sample"));
        }
        let next = samples.get(i + 1).map(|s| s.pts);
        let fallback =
            if sample.duration > 0 { sample.duration } else { out.last().copied().unwrap_or(0) };
        out.push(sample_duration(sample.pts, next, fallback)?);
    }
    Ok(out)
}

fn end_pts(input: &TrackInput<'_>, durations: &[u32]) -> i64 {
    let last = input.samples.last().map_or(0, |s| s.pts);
    last.saturating_add(i64::from(durations.last().copied().unwrap_or(0))).min(input.content_end)
}

/// The video's whole span, or the audio's when there is no video.
fn default_window(inputs: &[TrackInput<'_>], durations: &[Vec<u32>]) -> Result<Window> {
    let span = |i: usize, input: &TrackInput<'_>| {
        let ts = input.spec.timescale();
        let first = input.samples.first().map_or(0, |s| s.pts).max(input.content_start);
        let end = end_pts(input, durations.get(i).map_or(&[], Vec::as_slice));
        (MediaTime::new(first, ts), MediaTime::new(end, ts))
    };
    if let Some(i) = inputs.iter().position(|t| t.spec.is_video())
        && let Some(input) = inputs.get(i)
    {
        let (start, end) = span(i, input);
        return Ok(Window { start, end });
    }
    let spans: Vec<_> = inputs.iter().enumerate().map(|(i, t)| span(i, t)).collect();
    let start = spans.iter().map(|s| s.0).min().ok_or(MediaError::InvalidInput("no tracks"))?;
    let end = spans.iter().map(|s| s.1).max().ok_or(MediaError::InvalidInput("no tracks"))?;
    Ok(Window { start, end })
}

fn plan_track(
    input: &TrackInput<'_>,
    durations: &[u32],
    window: Window,
    movie_ts: u32,
) -> Option<Edit> {
    let media_origin = input.samples.first()?.pts;
    let timing = EditInput {
        timescale: input.spec.timescale(),
        media_origin,
        end_pts: end_pts(input, durations),
        content_start: input.content_start.max(media_origin),
    };
    plan(&timing, window.start, Some(window.end), movie_ts)
}

/// Chunks of each written track by half-second slot, in slot order, then track order.
fn plan_chunks(inputs: &[TrackInput<'_>], written: &[usize]) -> Vec<(i64, Chunk)> {
    let mut chunks = Vec::new();
    for &track in written {
        let Some(input) = inputs.get(track) else { continue };
        let ts = i128::from(input.spec.timescale());
        let slot_of =
            |pts: i64| i64::try_from((i128::from(pts) * SLOTS_PER_SEC).div_euclid(ts)).unwrap_or(0);
        let mut start = 0;
        while let Some(first) = input.samples.get(start) {
            let slot = slot_of(first.pts);
            let count = input
                .samples
                .get(start..)
                .map_or(0, |rest| rest.iter().take_while(|s| slot_of(s.pts) == slot).count());
            chunks.push((
                slot,
                Chunk { track, first: start, count: u32::try_from(count).unwrap_or(u32::MAX) },
            ));
            start += count.max(1);
        }
    }
    chunks.sort_by_key(|(slot, chunk)| (*slot, chunk.track));
    chunks
}

struct Layout<'a> {
    inputs: &'a [TrackInput<'a>],
    durations: &'a [Vec<u32>],
    edits: &'a [Option<Edit>],
    written: &'a [usize],
    chunks: &'a [(i64, Chunk)],
}

impl Layout<'_> {
    /// Appends `moov` with chunk offsets from `base`, the file offset of the first sample byte.
    fn moov(&self, out: &mut BoxBuf, movie: &MovieHeader, base: u64) -> Result<()> {
        let mut per_track: Vec<(Vec<u32>, Vec<u64>)> =
            vec![(Vec::new(), Vec::new()); self.inputs.len()];
        let mut offset = base;
        for (_, chunk) in self.chunks {
            let input = &self.inputs[chunk.track];
            let (counts, offsets) = &mut per_track[chunk.track];
            counts.push(chunk.count);
            offsets.push(offset);
            let end = chunk.first + usize::try_from(chunk.count).unwrap_or(0);
            offset +=
                input.samples[chunk.first..end].iter().map(|s| u64::from(s.size)).sum::<u64>();
        }
        let mut sizes = Vec::with_capacity(self.written.len());
        let mut syncs = Vec::with_capacity(self.written.len());
        for &i in self.written {
            let samples = &self.inputs[i].samples;
            sizes.push(samples.iter().map(|s| s.size).collect::<Vec<_>>());
            let sync: Vec<u32> =
                (1..).zip(samples).filter(|(_, s)| s.keyframe).map(|(n, _)| n).collect();
            syncs.push(sync);
        }
        let mut boxes = Vec::with_capacity(self.written.len());
        let mut first_audio = true;
        for (slot, &i) in self.written.iter().enumerate() {
            let input = &self.inputs[i];
            let durations = &self.durations[i];
            let (counts, offsets) = &per_track[i];
            let all_sync = syncs[slot].len() == input.samples.len();
            let enabled = input.spec.is_video() || std::mem::replace(&mut first_audio, false);
            boxes.push(TrackBox {
                id: u32::try_from(slot + 1).unwrap_or(u32::MAX),
                spec: input.spec,
                edit: self.edits[i].unwrap_or(Edit::IDENTITY),
                media_duration: durations.iter().map(|d| u64::from(*d)).sum(),
                tables: Some(SampleTables {
                    durations,
                    sizes: &sizes[slot],
                    sync: (!all_sync).then_some(syncs[slot].as_slice()),
                    chunk_counts: counts,
                    chunk_offsets: offsets,
                }),
                enabled,
            });
        }
        write_moov(out, movie, &boxes, false).map(|_| ())
    }
}

fn part_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

/// The file contents: the head (`ftyp`, `moov`), the `mdat` header and the payload.
struct Contents<'a> {
    head: &'a [u8],
    payload: u64,
    mdat_header: u64,
    chunks: &'a [(i64, Chunk)],
}

/// Writes the contents to `<path>.part`, syncs it and renames it to `path`; returns the size.
fn write_file(path: &Path, contents: &Contents<'_>, source: &mut dyn SampleSource) -> Result<u64> {
    let part = part_path(path);
    match write_part(&part, contents, source) {
        Ok(bytes) => {
            fs::rename(&part, path).map_err(|e| MediaError::io("rename", &part, e))?;
            Ok(bytes)
        }
        Err(error) => {
            // The partial file is useless; if removing it fails too, the `.part` stays behind
            // and the original error is the one worth reporting.
            let _cleanup = fs::remove_file(&part);
            Err(error)
        }
    }
}

fn write_part(part: &Path, contents: &Contents<'_>, source: &mut dyn SampleSource) -> Result<u64> {
    let head = u64::try_from(contents.head.len()).unwrap_or(u64::MAX);
    let len = head + contents.mdat_header + contents.payload;
    let mut out = DirectFile::create(part, len)?;
    out.write_all(contents.head)?;
    if contents.mdat_header == 16 {
        out.write_all(&1u32.to_be_bytes())?;
        out.write_all(b"mdat")?;
        out.write_all(&(contents.payload + 16).to_be_bytes())?;
    } else {
        let size = u32::try_from(contents.payload + 8).map_err(|_| MediaError::TooLarge("mdat"))?;
        out.write_all(&size.to_be_bytes())?;
        out.write_all(b"mdat")?;
    }
    for (_, chunk) in contents.chunks {
        for sample in chunk.first..chunk.first + usize::try_from(chunk.count).unwrap_or(0) {
            out.write_all(source.bytes(chunk.track, sample)?)?;
        }
    }
    out.finish(len)?;
    Ok(len)
}
