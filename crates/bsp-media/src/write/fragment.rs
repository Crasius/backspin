//! [`FragmentWriter`]: long recordings as fragmented MP4, crash-safe (PL-08).
//!
//! Layout: `ftyp` and `moov` (empty sample tables, `mvex`), then one `moof` + `mdat` per GOP,
//! and at [`FragmentWriter::finish`] an `mfra` index plus the real durations patched into the
//! init segment. Each fragment is written in full (moof, mdat header, then each track's bytes)
//! before the next one starts, so a file cut at any byte opens and plays to its last whole
//! fragment; the reader drops the torn tail. Without `finish` the durations stay 0, which every
//! reader treats as "sum the fragments".
//!
//! - Fragment boundaries: a video keyframe starts a new fragment, so each one is a closed GOP
//!   (1 s at the encoder's settings). Audio samples join the fragment that is open when they
//!   arrive; each track's `tfdt` places them on its own timeline, so the boundary need not be
//!   time-aligned across tracks.
//! - Init timing: the init segment is written with the first fragment, once the first pts of
//!   every track is known, because the edit lists need them (the presentation starts at the first
//!   video keyframe; audio that started earlier is hidden, priming too). A track with no sample
//!   by then starts at the presentation start and its priming is not hidden (a few ms of encoder
//!   delay, audible only if a source starts more than one GOP late).
//! - Bounded memory: the open fragment's bytes, at most [`MAX_FRAGMENT_BYTES`]; above that the
//!   fragment is cut early (it then starts without a keyframe, which is valid but not a seek
//!   point). Video before the first keyframe and samples before a track's media origin are
//!   dropped and counted ([`RecordingSummary::dropped`]).
//! - Durability: [`Durability::ProcessCrash`] (the default) hands every fragment to the OS
//!   before the next one starts; a crash of the recorder loses nothing written, a power loss
//!   loses what Windows had not flushed yet (its lazy writer flushes within seconds).
//!   [`Durability::PowerLoss`] adds `FlushFileBuffers` (`sync_data`) after each fragment: one
//!   disk flush per second on the writer thread, never on a pipeline thread (PL-01).
//! - Allocation: after warm-up (the largest GOP so far sized the buffers), `push` and the
//!   per-fragment write allocate nothing; the access-point index reserves two hours of fragments
//!   up front and grows amortised after that.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};

use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;

use crate::boxes::{BoxBuf, MP4_EPOCH_OFFSET_SECS};
use crate::error::{MediaError, Result};
use crate::track::{MediaTime, Sample, TrackSpec};
use crate::write::check_track_mix;
use crate::write::fragment_track::FragmentTrack;
use crate::write::moof::{TrafRun, write_mfra, write_moof};
use crate::write::moov::{MovieHeader, Patches, TrackBox, write_ftyp, write_moov};

/// The cap on one fragment's bytes (a 1 s GOP at 100 Mbps is about 12.5 MB).
pub const MAX_FRAGMENT_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Durability {
    /// Every fragment reaches the OS before the next starts (module doc).
    #[default]
    ProcessCrash,
    /// Every fragment is also flushed to the disk.
    PowerLoss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingSummary {
    pub duration: TimeSpan,
    pub bytes: ByteSize,
    pub fragments: u32,
    /// Samples written per track.
    pub samples: Vec<u64>,
    /// Samples dropped: video before the first keyframe, samples before their track's origin.
    pub dropped: u64,
}

pub struct FragmentWriter {
    path: PathBuf,
    file: File,
    durability: Durability,
    created: u64,
    tracks: Vec<FragmentTrack>,
    video: Option<usize>,
    movie_timescale: u32,
    boxes: BoxBuf,
    sequence: u32,
    position: u64,
    init: Option<Patches>,
    dropped: u64,
}

impl FragmentWriter {
    /// Creates `path` (never overwriting a file) for `tracks`; nothing is written until the
    /// first fragment is complete.
    pub fn create(
        path: &Path,
        tracks: &[TrackSpec],
        durability: Durability,
        created: Option<WallTime>,
    ) -> Result<Self> {
        check_track_mix(tracks.iter())?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| MediaError::io("create", path, e))?;
        let video = tracks.iter().position(TrackSpec::is_video);
        let movie_timescale =
            video.and_then(|v| tracks.get(v)).or(tracks.first()).map_or(1, TrackSpec::timescale);
        let tracks =
            tracks.iter().zip(1..).map(|(spec, id)| FragmentTrack::new(spec, id)).collect();
        let created = created.map_or(0, |w| {
            u64::try_from(w.as_unix_millis() / 1000 + MP4_EPOCH_OFFSET_SECS).unwrap_or(0)
        });
        Ok(Self {
            path: path.to_path_buf(),
            file,
            durability,
            created,
            tracks,
            video,
            movie_timescale,
            boxes: BoxBuf::new(),
            sequence: 1,
            position: 0,
            init: None,
            dropped: 0,
        })
    }

    /// Adds one sample of track `track` (an index into the specs given to `create`). Samples of
    /// a track arrive in pts order; tracks may interleave in any order.
    pub fn push(&mut self, track: usize, sample: Sample<'_>) -> Result<()> {
        let is_video = Some(track) == self.video;
        let state = self.tracks.get(track).ok_or(MediaError::InvalidInput("track index"))?;
        let data = state.spec.stored(sample.data);
        let size = u32::try_from(data.len()).map_err(|_| MediaError::TooLarge("sample"))?;
        if size == 0 {
            return Err(MediaError::InvalidInput("an empty sample"));
        }
        if state.last_pts.is_some_and(|last| sample.pts <= last) {
            return Err(MediaError::InvalidInput("timestamps must increase within a track"));
        }
        let before_first_keyframe = is_video && state.last_pts.is_none() && !sample.keyframe;
        if before_first_keyframe || state.media_origin.is_some_and(|origin| sample.pts < origin) {
            self.dropped += 1;
            return Ok(());
        }
        if self.starts_fragment(is_video, sample.keyframe, data.len()) {
            self.flush()?;
        }
        let state = self.tracks.get_mut(track).ok_or(MediaError::InvalidInput("track index"))?;
        state.append(&sample, data, size)
    }

    /// Fragments written so far.
    pub fn fragments(&self) -> u32 {
        self.sequence - 1
    }

    /// Bytes on disk so far.
    pub fn bytes_written(&self) -> u64 {
        self.position
    }

    fn starts_fragment(&self, is_video: bool, keyframe: bool, len: usize) -> bool {
        let pending: usize = self.tracks.iter().map(|t| t.data.len()).sum();
        if pending == 0 {
            return false;
        }
        let video_pending =
            self.video.and_then(|v| self.tracks.get(v)).is_some_and(FragmentTrack::is_pending);
        let audio_only_second = self.video.is_none()
            && self.tracks.first().is_some_and(|t| {
                let span = t.last_pts.map_or(0, |last| last - t.first_pts);
                t.is_pending() && span >= i64::from(t.spec.timescale())
            });
        (is_video && keyframe && video_pending)
            || pending + len > MAX_FRAGMENT_BYTES
            || audio_only_second
    }

    /// Writes the open fragment (and the init segment before the first one).
    fn flush(&mut self) -> Result<()> {
        if !self.tracks.iter().any(FragmentTrack::is_pending) {
            return Ok(());
        }
        if self.init.is_none() {
            self.write_init()?;
        }
        let moof_offset = self.position;
        self.boxes.clear();
        let video = self.video;
        let runs =
            self.tracks.iter().enumerate().filter(|(_, t)| t.is_pending()).map(|(i, t)| TrafRun {
                track_id: t.id,
                decode_time: t.decode_time(),
                durations: &t.durations,
                sizes: &t.sizes,
                keyframes: (Some(i) == video).then_some(t.keyframes.as_slice()),
            });
        write_moof(&mut self.boxes, self.sequence, runs)?;
        let data_len: usize = self.tracks.iter().map(|t| t.data.len()).sum();
        let mdat = u32::try_from(data_len + 8).map_err(|_| MediaError::TooLarge("fragment"))?;
        self.boxes.u32(mdat);
        self.boxes.bytes(b"mdat");
        let io = |e| MediaError::io("write", &self.path, e);
        self.file.write_all(self.boxes.as_slice()).map_err(io)?;
        for track in &self.tracks {
            self.file.write_all(&track.data).map_err(io)?;
        }
        if self.durability == Durability::PowerLoss {
            self.file.sync_data().map_err(|e| MediaError::io("flush", &self.path, e))?;
        }
        self.position += u64::try_from(self.boxes.len() + data_len).unwrap_or(u64::MAX);
        let mut traf_number: u8 = 0;
        for (i, track) in self.tracks.iter_mut().enumerate().filter(|(_, t)| t.is_pending()) {
            traf_number += 1;
            track.close_fragment(moof_offset, traf_number, Some(i) == video);
        }
        self.sequence += 1;
        Ok(())
    }

    /// Fixes each track's media origin and edit, then writes `ftyp` and `moov` (module doc).
    fn write_init(&mut self) -> Result<()> {
        let start = self.presentation_start();
        let movie_ts = self.movie_timescale;
        for track in &mut self.tracks {
            track.fix_edit(start, movie_ts);
        }
        let boxes: Vec<TrackBox<'_>> = self
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| TrackBox {
                id: t.id,
                spec: &t.spec,
                edit: t.edit,
                media_duration: 0,
                tables: None,
                enabled: Some(i) == self.video
                    || self.tracks.iter().position(|t| !t.spec.is_video()) == Some(i),
            })
            .collect();
        let movie = MovieHeader { timescale: movie_ts, duration: 0, created: self.created };
        let mut init = BoxBuf::new();
        write_ftyp(&mut init)?;
        let patches = write_moov(&mut init, &movie, &boxes, true)?;
        self.file.write_all(init.as_slice()).map_err(|e| MediaError::io("write", &self.path, e))?;
        self.position = u64::try_from(init.len()).unwrap_or(u64::MAX);
        self.init = Some(patches);
        Ok(())
    }

    /// The first video keyframe, or the earliest audio when no video arrived yet.
    fn presentation_start(&self) -> MediaTime {
        let first = |t: &FragmentTrack| MediaTime::new(t.first_pts, t.spec.timescale());
        if let Some(video) = self.video.and_then(|v| self.tracks.get(v)).filter(|t| t.is_pending())
        {
            return first(video);
        }
        self.tracks
            .iter()
            .filter(|t| t.is_pending())
            .map(first)
            .min()
            .unwrap_or(MediaTime::new(0, 1))
    }

    /// Writes the last fragment, `mfra` and the real durations; syncs the file.
    pub fn finish(mut self) -> Result<RecordingSummary> {
        self.flush()?;
        if self.init.is_none() {
            self.write_init()?;
        }
        self.boxes.clear();
        write_mfra(&mut self.boxes, self.tracks.iter().map(|t| (t.id, t.access.as_slice())))?;
        self.file
            .write_all(self.boxes.as_slice())
            .map_err(|e| MediaError::io("write", &self.path, e))?;
        self.position += u64::try_from(self.boxes.len()).unwrap_or(u64::MAX);
        let movie_duration = self.patch_durations()?;
        self.file.sync_all().map_err(|e| MediaError::io("sync", &self.path, e))?;
        let duration =
            MediaTime::new(i64::try_from(movie_duration).unwrap_or(i64::MAX), self.movie_timescale)
                .as_span();
        Ok(RecordingSummary {
            duration,
            bytes: ByteSize::from_bytes(self.position),
            fragments: self.fragments(),
            samples: self.tracks.iter().map(|t| t.samples).collect(),
            dropped: self.dropped,
        })
    }

    /// Writes the presented durations into `mvhd`, `mehd`, `tkhd`, `elst` and `mdhd`.
    fn patch_durations(&self) -> Result<u64> {
        let Some(patches) = &self.init else { return Ok(0) };
        let mut movie_duration = 0;
        for (track, patch) in self.tracks.iter().zip(&patches.tracks) {
            let durations = track.durations(self.movie_timescale);
            movie_duration = movie_duration.max(durations.total);
            self.write_u64_at(patch.tkhd, durations.total)?;
            self.write_u64_at(patch.elst, durations.presented)?;
            self.write_u64_at(patch.mdhd, durations.media)?;
        }
        self.write_u64_at(patches.mvhd, movie_duration)?;
        if let Some(at) = patches.mehd {
            self.write_u64_at(at, movie_duration)?;
        }
        Ok(movie_duration)
    }

    fn write_u64_at(&self, at: usize, value: u64) -> Result<()> {
        let mut offset = u64::try_from(at).unwrap_or(u64::MAX);
        let bytes = value.to_be_bytes();
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let n = self
                .file
                .seek_write(rest, offset)
                .map_err(|e| MediaError::io("write", &self.path, e))?;
            if n == 0 {
                return Err(MediaError::io(
                    "write",
                    &self.path,
                    std::io::ErrorKind::WriteZero.into(),
                ));
            }
            rest = rest.get(n..).unwrap_or_default();
            offset += u64::try_from(n).unwrap_or(0);
        }
        Ok(())
    }
}
