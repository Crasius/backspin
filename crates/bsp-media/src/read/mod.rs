//! The reader for both layouts this crate writes (and plain MP4 and fragmented MP4 files of the
//! same shape from other tools): [`Mp4File::open`] parses `moov` and every `moof` into one sample
//! table per track; sample bytes are read on demand with positioned reads, so a recording of
//! hours costs its index (about 32 bytes per sample), not its size.
//!
//! The bytes come from a [`ByteSource`]: a file on this PC ([`Mp4File::open`]), or any other
//! source of ranged reads ([`Mp4File::from_source`]), which is how a clip only in the cloud plays.
//! A [`Layout`] keeps what the open of a fragmented recording read, so a remote source
//! opens one without fetching a block per fragment ([`Mp4File::from_layout`]).
//!
//! A platform that streams the picture and the sound as two files (a DASH rendition each, with a
//! `sidx`: module `sidx`) plays as one clip: [`Mp4File::join`] puts the tracks of both on the
//! timeline the two files share, each read from its own source. [`Rendition::probe`] tells an
//! add-on before it serves one whether the player decodes it ([`Refusal`] says why not).
//!
//! Robustness (RS-DONT-04): every structure is bounds-checked and ends in a typed error; a
//! fragmented file cut mid-write keeps its whole fragments and drops the torn tail; a plain file
//! cut inside `mdat` keeps the samples whose bytes are complete. [`Mp4File::truncated`] tells.

#[cfg(any(test, feature = "test-support"))]
mod counting;
mod esds;
mod file;
#[cfg(any(test, feature = "test-support"))]
mod fixture;
mod fragments;
mod layout;
#[cfg(test)]
mod layout_tests;
mod moov;
mod rendition;
#[cfg(test)]
mod rendition_tests;
mod sidx;
mod source;
#[cfg(test)]
mod source_tests;
mod stbl;
mod walk;

#[cfg(any(test, feature = "test-support"))]
pub use counting::{CountingSource, ReadLog};
pub use file::{FrameData, Mp4File};
#[cfg(any(test, feature = "test-support"))]
pub use fixture::{Half, write_rendition};
pub use layout::Layout;
pub use rendition::{Refusal, Rendition};
pub use source::{ByteSource, FileSource, SourceIdentity};

use std::ops::RangeInclusive;

use bsp_model::time::TimeSpan;

use crate::edit::Edit;
use crate::track::{MediaTime, Rounding, TrackSpec, rescale};
use file::order::Order;

/// One sample in the file: where its bytes are and when it plays, in track ticks on the media
/// timeline (0 = the track's first decode time). A video whose file stores its frames in another order
/// than they are shown in has them in the order shown (`file::order`); then the keyframes are those a
/// decoder can start at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleInfo {
    pub offset: u64,
    pub size: u32,
    pub pts: i64,
    pub duration: u32,
    pub keyframe: bool,
}

/// One track of an opened file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub id: u32,
    pub spec: TrackSpec,
    pub edit: Edit,
    pub samples: Vec<SampleInfo>,
    /// How the samples of a video lie in the file when that is not the order shown.
    order: Option<Order>,
    movie_timescale: u32,
    /// Which file of a joined clip its samples are read from ([`Mp4File::join`]): 0, or 1 for
    /// the second.
    source: u8,
}

impl Track {
    pub fn timescale(&self) -> u32 {
        self.spec.timescale()
    }

    /// Whether its samples are stored in another order than they are shown in: copied one after the other
    /// they make no video.
    pub fn is_reordered(&self) -> bool {
        self.order.is_some()
    }

    /// The end of the last sample in media ticks.
    pub fn media_end(&self) -> i64 {
        self.samples.iter().map(|s| s.pts.saturating_add(i64::from(s.duration))).max().unwrap_or(0)
    }

    /// Ticks to add to a media pts to get its presentation time (in this track's ticks).
    pub fn shift(&self) -> i64 {
        self.edit.shift(self.timescale(), self.movie_timescale)
    }

    /// The presented media range `[start, end)` in media ticks.
    pub fn presented_range(&self) -> (i64, i64) {
        let start = self.edit.media_time;
        let end = self
            .edit
            .duration_ticks(self.timescale(), self.movie_timescale)
            .map_or(self.media_end(), |d| start.saturating_add(d).min(self.media_end()));
        (start, end.max(start))
    }

    /// The samples that show: from the one at the presented start, which may have begun before it, to the
    /// last one that starts before the presented end. `None` when none does.
    pub fn presented_samples(&self) -> Option<RangeInclusive<usize>> {
        let (start, end) = self.presented_range();
        let last = self.sample_at(end.saturating_sub(1)).filter(|_| start < end)?;
        let first = self.sample_at(start).unwrap_or(0);
        (first <= last).then_some(first..=last)
    }

    /// When media tick `pts` is presented, from the file's presentation start.
    pub fn presentation_time(&self, pts: i64) -> TimeSpan {
        self.spec.span(pts.saturating_add(self.shift()))
    }

    /// The media tick presented at `at` from the file's presentation start (may lie outside
    /// the samples).
    pub fn media_pts_at(&self, at: TimeSpan) -> i64 {
        MediaTime::from_span(at, self.timescale()).value.saturating_sub(self.shift())
    }

    /// The presented length (the empty edit excluded).
    pub fn presented_duration(&self) -> TimeSpan {
        let (start, end) = self.presented_range();
        self.spec.span(end - start)
    }

    /// The sample presented at media tick `pts`: the last one starting at or before it.
    pub fn sample_at(&self, pts: i64) -> Option<usize> {
        self.samples.partition_point(|s| s.pts <= pts).checked_sub(1)
    }

    /// The picture that shows `at` this time from the file's presentation start, for a video that lies
    /// over another one: none before its first, none from its end on.
    ///
    /// A time comes rounded to 100 ns, so it may lie half of that before the picture it means. That half
    /// is added before the ticks are counted, rounded down: never the picture before, also where a tick is
    /// as long as a picture.
    pub fn shown_at(&self, at: TimeSpan) -> Option<usize> {
        const HALVES: u32 = 20_000_000;
        let halves = at.as_hns().saturating_mul(2).saturating_add(1);
        let ticks = rescale(halves, HALVES, self.timescale(), Rounding::Floor);
        let tick = ticks.saturating_sub(self.shift());
        let (start, end) = self.presented_range();
        (start..end).contains(&tick).then(|| self.sample_at(tick)).flatten()
    }

    /// The keyframe at or before sample `index`.
    pub fn keyframe_at_or_before(&self, index: usize) -> Option<usize> {
        self.samples.get(..=index)?.iter().rposition(|s| s.keyframe)
    }
}
