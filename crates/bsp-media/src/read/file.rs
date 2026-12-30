//! [`Mp4File`]: an opened file's sample tables, and the sample access API over its
//! [`ByteSource`], or over the two sources of a joined clip ([`Mp4File::join`]).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

pub(in crate::read) mod order;

use std::fs::File;
use std::ops::Range;
use std::path::Path;

use bsp_model::time::TimeSpan;

use crate::error::{MediaError, Result};
use crate::read::file::order::Stored;
use crate::read::layout::Layout;
use crate::read::source::{ByteSource, FileSource, read_exact_at};
use crate::read::walk::{Assembly, walk};
use crate::read::{SampleInfo, Track};
use crate::track::MediaTime;

/// What a decoder takes for one frame of a video ([`Mp4File::read_frame`]): stored samples in the order
/// they are decoded in, each with the frame it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameData {
    frame: usize,
    bytes: Vec<u8>,
    /// Where each sample ends in `bytes`, and its frame.
    samples: Vec<(usize, usize)>,
}

impl FrameData {
    /// The sample `bytes`, which is frame `frame`.
    pub fn of(frame: usize, bytes: Vec<u8>) -> Self {
        Self { frame, samples: vec![(bytes.len(), frame)], bytes }
    }

    /// The frame it is for, by its place among the track's samples.
    pub const fn frame(&self) -> usize {
        self.frame
    }

    /// The samples one after the other.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Where each sample lies in the bytes, and its frame.
    pub fn samples(&self) -> impl Iterator<Item = (Range<usize>, usize)> + '_ {
        let starts = std::iter::once(0).chain(self.samples.iter().map(|(end, _)| *end));
        starts.zip(&self.samples).map(|(start, (end, frame))| (start..*end, *frame))
    }

    /// `samples`, each with its frame, for frame `frame`: what a damaged file would give.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with(frame: usize, samples: &[(usize, Vec<u8>)]) -> Self {
        let mut data = Self { frame, ..Self::default() };
        for (own, bytes) in samples {
            data.bytes.extend_from_slice(bytes);
            data.samples.push((data.bytes.len(), *own));
        }
        data
    }

    /// Reads what `frame` needs in place of what it held.
    fn read(&mut self, frame: usize, source: &dyn ByteSource, needs: &[Stored]) -> Result<()> {
        self.frame = frame;
        self.bytes.clear();
        self.samples.clear();
        for stored in needs {
            let at = self.bytes.len();
            let size = usize::try_from(stored.size).map_err(|_| MediaError::TooLarge("sample"))?;
            self.bytes.resize(at + size, 0);
            let own = self.bytes.get_mut(at..).unwrap_or_default();
            read_exact_at(source, own, stored.offset)?;
            self.samples.push((at + size, stored.frame as usize));
        }
        Ok(())
    }
}

pub struct Mp4File {
    source: Box<dyn ByteSource>,
    /// The second file's source after a join; a track names which it reads from.
    second: Option<Box<dyn ByteSource>>,
    size: u64,
    fragmented: bool,
    truncated: bool,
    movie_timescale: u32,
    tracks: Vec<Track>,
}

impl Mp4File {
    /// Opens the file at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_source(Box::new(FileSource::open(path)?))
    }

    /// [`Self::open`] of `file`, open already, which lay at `path`.
    pub fn of_file(file: File, path: &Path) -> Result<Self> {
        Self::from_source(Box::new(FileSource::of(file, path)?))
    }

    /// Opens `source` by walking its top-level boxes: one small read per box, and the bodies of
    /// `moov` and every `moof`. A fast-start clip so costs the bytes before its `mdat`; a
    /// fragmented recording a read per fragment, which is what a [`Layout`] saves a remote
    /// source.
    pub fn from_source(source: Box<dyn ByteSource>) -> Result<Self> {
        let mut assembly = Assembly::new(source.len());
        walk(source.as_ref(), &mut assembly, None)?;
        Self::assembled(source, assembly)
    }

    /// Opens `source` from the layout of an earlier walk, without reading it. `InvalidInput`
    /// when the layout was made for another object ([`Layout::describes`]).
    pub fn from_layout(source: Box<dyn ByteSource>, layout: &Layout) -> Result<Self> {
        if !layout.describes(source.as_ref()) {
            return Err(MediaError::InvalidInput("the layout of another object"));
        }
        let mut assembly = Assembly::new(source.len());
        layout.replay(&mut assembly)?;
        Self::assembled(source, assembly)
    }

    fn assembled(source: Box<dyn ByteSource>, assembly: Assembly) -> Result<Self> {
        let movie = assembly.finish()?;
        Ok(Self {
            size: source.len(),
            source,
            second: None,
            fragmented: movie.fragmented,
            truncated: movie.truncated,
            movie_timescale: movie.timescale,
            tracks: movie.tracks,
        })
    }

    /// The clip of `self` and `other`, two files of one presentation (a platform's video and
    /// audio renditions): the tracks of both, `other`'s after `self`'s, each read from its own
    /// file's source. The two share a timeline as DASH renditions of one video do: each track
    /// keeps its own edit and timescales, so a pts compares across the files as across the
    /// tracks of one file (`track` module doc). `InvalidInput` when both hold a video track (the
    /// player shows one picture) or either is joined already.
    pub fn join(self, other: Self) -> Result<Self> {
        if self.video_track().is_some() && other.video_track().is_some() {
            return Err(MediaError::InvalidInput("two files with a video track each"));
        }
        if self.second.is_some() || other.second.is_some() {
            return Err(MediaError::InvalidInput("a clip of more than two files"));
        }
        let mut tracks = self.tracks;
        tracks.extend(other.tracks.into_iter().map(|track| Track { source: 1, ..track }));
        Ok(Self {
            source: self.source,
            second: Some(other.source),
            size: self.size.saturating_add(other.size),
            fragmented: self.fragmented || other.fragmented,
            truncated: self.truncated || other.truncated,
            movie_timescale: self.movie_timescale,
            tracks,
        })
    }

    /// The source the samples are read from; the first file's in a joined clip.
    pub fn source(&self) -> &dyn ByteSource {
        self.source.as_ref()
    }

    /// The path of the file, or the one its source names for errors.
    pub fn path(&self) -> &Path {
        self.source.path()
    }

    /// The bytes of the file; of both files in a joined clip.
    pub fn file_size(&self) -> u64 {
        self.size
    }

    pub fn is_fragmented(&self) -> bool {
        self.fragmented
    }

    /// Whether a torn tail was dropped: a recording cut mid-write, or a clip cut inside `mdat`.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn movie_timescale(&self) -> u32 {
        self.movie_timescale
    }

    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    pub fn track(&self, index: usize) -> Option<&Track> {
        self.tracks.get(index)
    }

    pub fn video_track(&self) -> Option<usize> {
        self.tracks.iter().position(|t| t.spec.is_video())
    }

    /// Indices of the audio tracks, in file order.
    pub fn audio_tracks(&self) -> impl Iterator<Item = usize> + '_ {
        self.tracks.iter().enumerate().filter(|(_, t)| !t.spec.is_video()).map(|(i, _)| i)
    }

    /// The presented duration: the longest track, its empty edit included.
    pub fn duration(&self) -> TimeSpan {
        let ticks = self
            .tracks
            .iter()
            .filter(|t| !t.samples.is_empty())
            .map(|t| {
                let (start, end) = t.presented_range();
                // The track's own file's movie timescale: a joined clip has two.
                let empty =
                    MediaTime::new(i64::try_from(t.edit.empty).unwrap_or(0), t.movie_timescale);
                empty.as_span() + t.spec.span(end - start)
            })
            .max();
        ticks.unwrap_or(TimeSpan::ZERO)
    }

    /// The keyframe at or before media tick `pts` of `track`.
    pub fn keyframe_at_or_before(&self, track: usize, pts: i64) -> Option<usize> {
        let track = self.tracks.get(track)?;
        track.keyframe_at_or_before(track.sample_at(pts)?)
    }

    /// Reads sample `index` of `track` into `buf` (resized to the sample; no allocation when its
    /// capacity suffices).
    pub fn read_sample(&self, track: usize, index: usize, buf: &mut Vec<u8>) -> Result<()> {
        let (track, sample) = self.sample(track, index)?;
        let len = usize::try_from(sample.size).map_err(|_| MediaError::TooLarge("sample"))?;
        buf.resize(len, 0);
        read_exact_at(self.source_of(track), buf, sample.offset)
    }

    /// Reads what a decoder needs for frame `index` of the video `track` beyond what the frames before it
    /// needed: its sample, or in a video that is stored in another order than shown ([`order`])
    /// several, one or none.
    pub fn read_frame(&self, track: usize, index: usize, data: &mut FrameData) -> Result<()> {
        let (track, sample) = self.sample(track, index)?;
        let source = self.source_of(track);
        match &track.order {
            Some(order) => data.read(index, source, order.of_frame(index)),
            None => data.read(index, source, &[own(index, sample)?]),
        }
    }

    /// The same for the keyframe a decoder starts at: its own sample alone, without the frames that lead
    /// it, which nobody can decode from here ([`order`]).
    pub fn read_start(&self, track: usize, keyframe: usize, data: &mut FrameData) -> Result<()> {
        let (track, sample) = self.sample(track, keyframe)?;
        data.read(keyframe, self.source_of(track), &[own(keyframe, sample)?])
    }

    fn sample(&self, track: usize, index: usize) -> Result<(&Track, &SampleInfo)> {
        let track = self.tracks.get(track);
        let both = track.and_then(|track| Some((track, track.samples.get(index)?)));
        both.ok_or(MediaError::InvalidInput("sample index"))
    }

    /// Fills `buf` with the bytes from `offset` on of the file `track` lies in.
    pub(crate) fn read_at(&self, track: usize, offset: u64, buf: &mut [u8]) -> Result<()> {
        let track = self.tracks.get(track).ok_or(MediaError::InvalidInput("track"))?;
        read_exact_at(self.source_of(track), buf, offset)
    }

    /// Tells the source of `track` that sample `index` is read soon ([`ByteSource::will_read`]).
    pub fn will_read(&self, track: usize, index: usize) {
        let Some(track) = self.tracks.get(track) else { return };
        if let Some(sample) = track.samples.get(index) {
            self.source_of(track).will_read(sample.offset);
        }
    }

    fn source_of(&self, track: &Track) -> &dyn ByteSource {
        match (&self.second, track.source) {
            (Some(second), 1) => second.as_ref(),
            _ => self.source.as_ref(),
        }
    }

    /// The sample metadata of `track`.
    pub fn samples(&self, track: usize) -> &[SampleInfo] {
        self.tracks.get(track).map_or(&[], |t| t.samples.as_slice())
    }
}

/// `sample`, which is frame `index`, where its bytes lie.
fn own(index: usize, sample: &SampleInfo) -> Result<Stored> {
    let frame = u32::try_from(index).map_err(|_| MediaError::TooLarge("sample table"))?;
    Ok(Stored { offset: sample.offset, size: sample.size, frame })
}
