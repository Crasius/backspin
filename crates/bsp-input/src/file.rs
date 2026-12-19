//! The companion file `<stem>.bspinput`: a clip's input track beside its video. Not an MP4
//! track: the recording path learns no new track kind, a shared video carries no raw input, and
//! the library already handles a clip's companion files.
//!
//! **Format, version 2**, little endian:
//!
//! | Part | Bytes | Fields |
//! |---|---|---|
//! | Header | 16 | magic `BSPI`, `version: u16`, `flags: u16`, `lead_ms: u32` (time 0 of the track lies this long before the video's first frame), `auto_counts: u32` |
//! | Chunk header | 24 | `t0_ms: u32`, `count: u16`, `buttons: u8` (held at the chunk's start), `kind: u8`, `cum_x: i64`, `cum_y: i64` (summed counts before the chunk) |
//! | Mouse sample | 8 | `dt_ms: u16` from `t0_ms`, `dx: i16`, `dy: i16`, `buttons: u8` (held after the bin), `wheel: i8` |
//! | Key chunk start | 1 + 2n | `held_count: u8`, then that many `u16` key positions: the keys down at the chunk's start |
//! | Key sample | 6 | `dt_ms: u16`, `key: u16` (bit 15 is E0), `vkey: u8`, `state: u8` (0 up, 1 down, 2 the typing guard starts, 3 it ends) |
//! | Depth chunk start | 1 + 4n | `held_count: u8`, then that many pairs `key: u16`, `depth: u16`: the keys not at rest at the chunk's start |
//! | Depth sample | 6 | `dt_ms: u16`, `key: u16`, `depth: u16` (0 at rest, 65,535 bottomed out); a sample with key 0 is a mark: depth 1 says the depth is live from here, 0 that it is not |
//!
//! - **Flags.** Bit 0: keys were recorded. Bit 1: `auto_counts` holds the track's automatic
//!   sensitivity ([`crate::look::auto_counts`]); a cut writes its source's value, so a cut clip
//!   draws as its source did. Without the bit the reader computes it. Bit 2 (version 2): the
//!   file has a depth track.
//! - **Kind.** 0 a mouse chunk, 1 a key chunk, 3 a key chunk at whose start the typing guard
//!   holds, 2 (version 2) a depth chunk. A key chunk's `buttons` and sums are zero; a depth
//!   chunk's sums are zero and bit 0 of its `buttons` byte says whether the depth is live at
//!   the chunk's start.
//! - **Chunks** cover at most [`MAX_CHUNK_MS`] and [`MAX_CHUNK_SAMPLES`] samples and follow each
//!   other in time order. A second without movement writes no mouse chunk, one without a key
//!   change no key chunk, one without a depth change no depth chunk. Every chunk is a seek
//!   point: the position at a time is the chunk's sums plus its samples up to that time; the
//!   keys down are the held list of the last key chunk before it plus its samples; the depths
//!   are the list of the last depth chunk before it plus its samples. A reader scans the chunk
//!   headers once and loads only the chunks around the playhead ([`ChunkIndex`]).
//! - **Append-only.** A long recording appends one span per finished fragment
//!   ([`TrackWriter::append`]). A file that ends inside a chunk reads up to its last whole
//!   chunk, so a crash costs the last second (PL-08).
//! - **Versions.** The writer writes version 2. The reader takes versions 1 and 2 and refuses a
//!   higher one ([`ReadError::Newer`]). Version 2 added the depth chunk; it is a version and
//!   not a flag alone because a version 1 reader cannot step over a chunk kind it does not
//!   know: a chunk carries its sample count, not its length in bytes. A version 1 file has no
//!   depth and reads as before. A new field uses the reserved bits or a flag; a new layout
//!   raises the version and keeps this reader, which stops at a chunk kind it does not know.
//! - **Size**, ours, computed: at most 8 KB per second of continuous movement, 480 KB per
//!   minute; no movement, no bytes. Depth: about 146 KB per minute in a fight. No compression:
//!   it would save kilobytes and cost the seek points.
//!
//! - `write`: [`TrackWriter`] and [`write()`].
//! - `read`: [`ChunkIndex`] and [`read()`].
//! - `cut`: [`cut()`], the companion's side of the editor's lossless saves.
//! - `overview`: [`Overview`], one pass over a whole track for the timeline's lane.

mod cut;
mod overview;
mod read;
mod write;

use std::io;

pub use cut::cut;
pub use overview::Overview;
pub use read::{ChunkIndex, read};
pub use write::{TrackWriter, write};

/// The companion's file extension, without the dot.
pub const EXTENSION: &str = "bspinput";
/// What a clip's track holds before the video's first frame, and what a cut keeps before its in
/// point: the trail at the first frame is then already the trail the user made. Every model
/// reads at most this far back from the time it draws ([`crate::look::HISTORY_MS`]).
pub const LEAD_MS: u32 = 5_000;
/// The time one chunk covers at most.
pub const MAX_CHUNK_MS: u32 = 1_000;
/// The samples one chunk holds at most.
pub const MAX_CHUNK_SAMPLES: usize = 1_000;

const MAGIC: [u8; 4] = *b"BSPI";
const VERSION: u16 = 2;
const HEADER_LEN: usize = 16;
const CHUNK_HEADER_LEN: usize = 24;
const MOUSE_SAMPLE_LEN: usize = 8;
const KEY_SAMPLE_LEN: usize = 6;
const DEPTH_SAMPLE_LEN: usize = 6;
/// A key and its depth in a depth chunk's start list.
const DEPTH_HELD_LEN: usize = 4;
const FLAG_KEYS: u16 = 1;
const FLAG_AUTO_COUNTS: u16 = 2;
const FLAG_DEPTH: u16 = 4;
const KIND_MOUSE: u8 = 0;
const KIND_KEYS: u8 = 1;
const KIND_DEPTH: u8 = 2;
const KIND_KEYS_GUARDED: u8 = 3;
/// Bit 0 of a depth chunk's `buttons` byte: the depth is live at the chunk's start.
const DEPTH_LIVE: u8 = 1;

/// What a chunk holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChunkKind {
    Mouse,
    Keys,
    Depth,
}

impl ChunkKind {
    const ALL: [Self; 3] = [Self::Mouse, Self::Keys, Self::Depth];

    /// The kind a chunk header's byte names; `None` for one this build does not know.
    const fn from_byte(kind: u8) -> Option<Self> {
        match kind {
            KIND_MOUSE => Some(Self::Mouse),
            KIND_KEYS | KIND_KEYS_GUARDED => Some(Self::Keys),
            KIND_DEPTH => Some(Self::Depth),
            _ => None,
        }
    }
}

/// What a companion's header says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// Time 0 of the track lies this long before the video's first frame.
    pub lead_ms: u32,
    /// Whether keys were recorded; without them the keyboard part has nothing to show.
    pub keys_recorded: bool,
    /// The automatic sensitivity a cut carried over from its source, in counts per pad.
    pub auto_counts: Option<u32>,
    /// Whether the file has a depth track; without one every cap shows full or empty.
    pub depth_recorded: bool,
}

impl Header {
    fn to_bytes(self) -> [u8; HEADER_LEN] {
        let auto = self.auto_counts.filter(|counts| *counts > 0);
        let flags = if self.keys_recorded { FLAG_KEYS } else { 0 }
            | if auto.is_some() { FLAG_AUTO_COUNTS } else { 0 }
            | if self.depth_recorded { FLAG_DEPTH } else { 0 };
        let mut bytes = [0; HEADER_LEN];
        let parts = MAGIC
            .into_iter()
            .chain(VERSION.to_le_bytes())
            .chain(flags.to_le_bytes())
            .chain(self.lead_ms.to_le_bytes())
            .chain(auto.unwrap_or(0).to_le_bytes());
        for (byte, part) in bytes.iter_mut().zip(parts) {
            *byte = part;
        }
        bytes
    }

    fn from_bytes(bytes: [u8; HEADER_LEN]) -> Result<Self, ReadError> {
        let (magic, rest) = split::<4, 12>(bytes);
        if magic != MAGIC {
            return Err(ReadError::NotATrack);
        }
        let (version, rest) = split::<2, 10>(rest);
        let version = u16::from_le_bytes(version);
        if version > VERSION {
            return Err(ReadError::Newer { version });
        }
        let (flags, rest) = split::<2, 8>(rest);
        let flags = u16::from_le_bytes(flags);
        let (lead, auto) = split::<4, 4>(rest);
        let auto = u32::from_le_bytes(auto);
        Ok(Self {
            lead_ms: u32::from_le_bytes(lead),
            keys_recorded: flags & FLAG_KEYS != 0,
            auto_counts: (flags & FLAG_AUTO_COUNTS != 0 && auto > 0).then_some(auto),
            // Version 1 had no depth and gave the bit no meaning.
            depth_recorded: version >= 2 && flags & FLAG_DEPTH != 0,
        })
    }
}

/// Splits an array into its first `A` bytes and its other `B`; the caller's lengths add up.
fn split<const A: usize, const B: usize>(
    bytes: impl IntoIterator<Item = u8>,
) -> ([u8; A], [u8; B]) {
    let mut bytes = bytes.into_iter();
    let head = std::array::from_fn(|_| bytes.next().unwrap_or(0));
    let tail = std::array::from_fn(|_| bytes.next().unwrap_or(0));
    (head, tail)
}

/// Why a companion file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("the input track could not be read: {0}")]
    Io(#[from] io::Error),
    #[error("the file is not an input track")]
    NotATrack,
    /// The state "made by a newer version": this build shows the clip without its input layer.
    #[error("the input track was made by a newer version (format {version})")]
    Newer { version: u16 },
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;
