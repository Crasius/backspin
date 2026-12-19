//! [`ClipWriter`]: a complete, fast-start MP4 from samples in memory, borrowed as slices; nothing
//! is copied before the bytes go to the file. [`SourcedClip`]: the same file from samples whose
//! sizes and timing are known up front and whose bytes a [`SampleSource`] lends one at a time in
//! file order. The engine writes the replay ring's snapshots this way, so a clip whose blocks are
//! on the SSD is read a few blocks at a time, never whole into RAM.
//!
//! The presentation window defaults to the video's whole span (a ring clip starts at its
//! keyframe). A narrower window makes the edit lists start presentation inside the first GOP and
//! end it before the last sample, exact to the tick.

use std::path::Path;

use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::ByteSize;

use crate::edit::Edit;
use crate::error::{MediaError, Result};
use crate::track::{MediaTime, Sample, TrackSpec};
use crate::write::mp4::{SampleMeta, SampleSource, TrackInput, write_mp4};

/// One track and its samples in decode order.
#[derive(Clone, Copy, Debug)]
pub struct ClipTrack<'a> {
    pub spec: &'a TrackSpec,
    pub samples: &'a [Sample<'a>],
}

/// The presented part of a file: `[start, end)` on the tracks' common timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub start: MediaTime,
    pub end: MediaTime,
}

/// Writes one MP4 file; see the module doc.
#[derive(Clone, Copy, Debug)]
pub struct ClipWriter<'a> {
    pub tracks: &'a [ClipTrack<'a>],
    /// `None` presents the whole video.
    pub window: Option<Window>,
    /// The creation time stored in `mvhd` and `tkhd`.
    pub created: Option<WallTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipSummary {
    /// The presented duration.
    pub duration: TimeSpan,
    pub bytes: ByteSize,
    /// Per input track, in input order.
    pub tracks: Vec<TrackSummary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrackSummary {
    /// Samples written; 0 when the track had nothing inside the window and was left out.
    pub samples: usize,
    pub edit: Edit,
}

impl ClipWriter<'_> {
    /// Writes the file atomically (`<path>.part`, then a rename).
    pub fn write(&self, path: &Path) -> Result<ClipSummary> {
        let mut data: Vec<Vec<&[u8]>> = Vec::with_capacity(self.tracks.len());
        let mut inputs = Vec::with_capacity(self.tracks.len());
        for track in self.tracks {
            let bytes: Vec<&[u8]> =
                track.samples.iter().map(|s| track.spec.stored(s.data)).collect();
            let samples = track
                .samples
                .iter()
                .zip(&bytes)
                .map(|(s, b)| {
                    let size =
                        u32::try_from(b.len()).map_err(|_| MediaError::TooLarge("sample"))?;
                    Ok(SampleMeta { size, pts: s.pts, duration: s.duration, keyframe: s.keyframe })
                })
                .collect::<Result<Vec<_>>>()?;
            inputs.push(track_input(track.spec, samples));
            data.push(bytes);
        }
        write_mp4(path, &inputs, self.window, self.created, &mut MemorySource { data: &data })
    }
}

/// One track of a [`SourcedClip`]: its samples in decode order.
#[derive(Clone, Copy, Debug)]
pub struct SourcedTrack<'a> {
    pub spec: &'a TrackSpec,
    pub samples: &'a [SampleMeta],
}

/// Writes one MP4 file like [`ClipWriter`], with the bytes from a [`SampleSource`] (module doc).
/// The source lends what the file stores: AV1 without temporal delimiters.
#[derive(Clone, Copy, Debug)]
pub struct SourcedClip<'a> {
    pub tracks: &'a [SourcedTrack<'a>],
    /// `None` presents the whole video.
    pub window: Option<Window>,
    /// The creation time stored in `mvhd` and `tkhd`.
    pub created: Option<WallTime>,
}

impl SourcedClip<'_> {
    /// Writes the file atomically (`<path>.part`, then a rename), asking `source` for each
    /// sample's bytes once, in file order.
    pub fn write(&self, path: &Path, source: &mut dyn SampleSource) -> Result<ClipSummary> {
        let inputs: Vec<_> =
            self.tracks.iter().map(|t| track_input(t.spec, t.samples.to_vec())).collect();
        write_mp4(path, &inputs, self.window, self.created, source)
    }
}

/// A track as the writer takes it: presentation may start at its first sample, after the
/// audio priming.
fn track_input(spec: &TrackSpec, samples: Vec<SampleMeta>) -> TrackInput<'_> {
    let first = samples.first().map_or(0, |s| s.pts);
    let priming = spec.as_audio().map_or(0, |a| i64::from(a.priming));
    TrackInput { spec, samples, content_start: first + priming, content_end: i64::MAX }
}

struct MemorySource<'a, 'b> {
    data: &'a [Vec<&'b [u8]>],
}

impl SampleSource for MemorySource<'_, '_> {
    fn bytes(&mut self, track: usize, sample: usize) -> Result<&[u8]> {
        self.data
            .get(track)
            .and_then(|t| t.get(sample))
            .copied()
            .ok_or(MediaError::InvalidInput("sample index"))
    }
}
