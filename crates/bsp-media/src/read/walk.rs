//! The walk over a file's top-level boxes, and the [`Assembly`] that turns `moov` and every
//! `moof` into the sample tables.
//!
//! The two are apart so that a file opens the same way from its bytes and from a stored
//! [`Layout`](super::Layout): [`walk`] reads the boxes from the source and hands each body to
//! the assembly; a layout hands the bodies it kept to the same assembly and reads nothing.
//! [`walk`] can keep what it hands on (`keep`), which is how a layout is made, so the layout
//! holds exactly the boxes a fresh walk used and stops where that walk stopped. A `sidx` after
//! `moov` takes the walk straight from fragment to fragment (`sidx` module doc).

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use crate::boxes::{Reader, parse_header};
use crate::error::{MediaError, Result};
use crate::read::file::order::Order;
use crate::read::fragments::{Cursor, parse_moof};
use crate::read::moov::{MovieInfo, parse_moov, with_frame_rate};
use crate::read::sidx::{Subsegment, fragment_moof, parse_sidx};
use crate::read::source::{ByteSource, read_exact_at};
use crate::read::{SampleInfo, Track};

/// `moov` bodies above this are refused (a ten-hour plain MP4 index is far smaller).
pub(super) const MAX_MOOV: u64 = 512 << 20;
/// `moof` bodies above this are refused (ours hold a few KB).
pub(super) const MAX_MOOF: u64 = 64 << 20;

/// Which of the two boxes the reader parses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoxKind {
    Moov,
    Moof,
}

impl BoxKind {
    /// The largest body the reader takes.
    pub(super) fn limit(self) -> u64 {
        match self {
            Self::Moov => MAX_MOOV,
            Self::Moof => MAX_MOOF,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Moov => "moov",
            Self::Moof => "moof",
        }
    }
}

/// One box the walk handed to the assembly: where it starts in the file, and its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LaidBox {
    pub kind: BoxKind,
    /// The offset of the box's header.
    pub offset: u64,
    pub body: Vec<u8>,
}

/// What an opened file is made of.
pub(super) struct Movie {
    pub fragmented: bool,
    pub truncated: bool,
    pub timescale: u32,
    pub tracks: Vec<Track>,
}

/// Builds the sample tables of a file of `size` bytes from its `moov` and `moof` bodies, in
/// file order.
pub(super) struct Assembly {
    size: u64,
    movie: Option<MovieInfo>,
    cursor: Option<Cursor>,
    truncated: bool,
}

impl Assembly {
    pub(super) fn new(size: u64) -> Self {
        Self { size, movie: None, cursor: None, truncated: false }
    }

    /// A torn tail was dropped before this point of the file.
    pub(super) fn mark_truncated(&mut self) {
        self.truncated = true;
    }

    /// Takes one box; `false` when it is a fragment whose bytes run past the end of the file.
    /// Nothing may follow such a fragment: the cursor it advanced is not used again.
    pub(super) fn take(&mut self, kind: BoxKind, offset: u64, body: &[u8]) -> Result<bool> {
        match kind {
            BoxKind::Moov => self.moov(body).map(|()| true),
            BoxKind::Moof => self.moof(offset, body),
        }
    }

    fn moov(&mut self, body: &[u8]) -> Result<()> {
        let movie = parse_moov(body)?;
        let next_decode = vec![0; movie.tracks.len()];
        self.cursor = Some(Cursor { next_decode });
        self.movie = Some(movie);
        Ok(())
    }

    fn moof(&mut self, offset: u64, body: &[u8]) -> Result<bool> {
        let (Some(movie), Some(cursor)) = (self.movie.as_mut(), self.cursor.as_mut()) else {
            return Err(MediaError::Malformed("moof before moov"));
        };
        let samples = parse_moof(body, offset, &movie.tracks, cursor)?;
        if samples.iter().any(|(_, s)| past_end(s, self.size)) {
            return Ok(false);
        }
        for (track, sample) in samples {
            if let Some(t) = movie.tracks.get_mut(track) {
                t.samples.push(sample);
            }
        }
        Ok(true)
    }

    /// The tracks, each cut before its first sample whose bytes the file does not hold.
    pub(super) fn finish(self) -> Result<Movie> {
        let movie = self.movie.ok_or(MediaError::Malformed("no moov box"))?;
        let mut truncated = self.truncated;
        let mut tracks = Vec::with_capacity(movie.tracks.len());
        for info in movie.tracks {
            let mut samples = info.samples;
            if let Some(cut) = samples.iter().position(|s| past_end(s, self.size)) {
                samples.truncate(cut);
                truncated = true;
            }
            let spec = with_frame_rate(info.spec, &samples);
            let order = if spec.is_video() { Order::of(&mut samples)? } else { None };
            tracks.push(Track {
                id: info.id,
                spec,
                edit: info.edit,
                samples,
                order,
                movie_timescale: movie.timescale,
                source: 0,
            });
        }
        Ok(Movie { fragmented: movie.fragmented, truncated, timescale: movie.timescale, tracks })
    }
}

fn past_end(sample: &SampleInfo, size: u64) -> bool {
    sample.offset.saturating_add(u64::from(sample.size)) > size
}

/// Walks the top-level boxes of `source` into `assembly`: a header read per box, a body read for
/// `moov` and each `moof`, nothing of any `mdat`. With `keep`, every box the assembly took is
/// pushed there too.
pub(super) fn walk(
    source: &dyn ByteSource,
    assembly: &mut Assembly,
    mut keep: Option<&mut Vec<LaidBox>>,
) -> Result<()> {
    let size = source.len();
    let mut offset = 0;
    while offset < size {
        let mut head = [0u8; 16];
        let available = usize::try_from((size - offset).min(16)).unwrap_or(16);
        let head = head.get_mut(..available).unwrap_or_default();
        read_exact_at(source, head, offset)?;
        let header = match parse_header(&mut Reader::new(head)) {
            Ok(header) => header,
            Err(MediaError::Truncated(_)) => {
                assembly.mark_truncated();
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let end = header.size.map_or(size, |s| offset.saturating_add(s));
        if end > size {
            if &header.kind == b"moov" {
                return Err(MediaError::Truncated("moov"));
            }
            assembly.mark_truncated();
            return Ok(());
        }
        let kind = match &header.kind {
            b"moov" => Some(BoxKind::Moov),
            b"moof" => Some(BoxKind::Moof),
            _ => None,
        };
        let body_at = offset + u64::from(header.header_len);
        if let Some(kind) = kind {
            let body = read_body(source, body_at, end, kind)?;
            if !take(assembly, keep.as_deref_mut(), LaidBox { kind, offset, body })? {
                return Ok(());
            }
        } else if &header.kind == b"sidx" && assembly.movie.is_some() {
            let body = read_body(source, body_at, end, BoxKind::Moof)?;
            let subsegments = parse_sidx(&body, end)?;
            match follow_index(source, assembly, keep.as_deref_mut(), end, subsegments)? {
                Some(after) => {
                    offset = after;
                    continue;
                }
                None => return Ok(()),
            }
        }
        offset = end;
    }
    Ok(())
}

/// Hands `laid` to `assembly` and keeps it; `false` when it was a torn fragment, which ends the
/// walk with the file marked truncated.
fn take(assembly: &mut Assembly, keep: Option<&mut Vec<LaidBox>>, laid: LaidBox) -> Result<bool> {
    if !assembly.take(laid.kind, laid.offset, &laid.body)? {
        assembly.mark_truncated();
        return Ok(false);
    }
    if let Some(kept) = keep {
        kept.push(laid);
    }
    Ok(true)
}

/// Reads the fragment of every subsegment an index names (`sidx` module doc); where the walk goes
/// on after the last, or `None` when a torn subsegment ended it.
fn follow_index(
    source: &dyn ByteSource,
    assembly: &mut Assembly,
    mut keep: Option<&mut Vec<LaidBox>>,
    end: u64,
    subsegments: Vec<Subsegment>,
) -> Result<Option<u64>> {
    let mut after = end;
    for subsegment in subsegments {
        let Some((offset, body)) = fragment_moof(source, subsegment, assembly.size)? else {
            assembly.mark_truncated();
            return Ok(None);
        };
        if !take(assembly, keep.as_deref_mut(), LaidBox { kind: BoxKind::Moof, offset, body })? {
            return Ok(None);
        }
        after = subsegment.offset + subsegment.size;
    }
    Ok(Some(after))
}

fn read_body(source: &dyn ByteSource, start: u64, end: u64, kind: BoxKind) -> Result<Vec<u8>> {
    let len = end - start;
    if len > kind.limit() {
        return Err(MediaError::TooLarge(kind.name()));
    }
    let mut body = vec![0; usize::try_from(len).map_err(|_| MediaError::TooLarge(kind.name()))?];
    read_exact_at(source, &mut body, start)?;
    Ok(body)
}
