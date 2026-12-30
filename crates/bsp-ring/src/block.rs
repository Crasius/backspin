//! One block of the arena: its bytes, and what the ring knows of the packets in them.
//!
//! - **Bytes** ([`Block`]): a boxed buffer behind an `Arc`, so a snapshot and the spill thread
//!   share it without a copy.
//! - **Records.** A block names its own in the ring's log ([`Run`], `crate::records`). They come
//!   with it and leave with it, so an eviction and a snapshot touch blocks and never packets.
//! - **Bounds.** Per stream the pts of its first packet in the block, and of its newest packet in
//!   this block or any before it. A stream's pts rise, so the second is sorted over the blocks:
//!   a binary search finds the block that holds a stream's time, and the records in it settle
//!   the packet. Each stream has its own, since the streams reach the ring at different times: a
//!   keyframe's sound may lie in the block before it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;

use crate::records::Run;

/// The streams of the ring in merge order: video first, so it wins a tie in pts, then the
/// tracks in the order of [`AudioTrackKind::ALL`].
pub(crate) const STREAMS: usize = 1 + AudioTrackKind::ALL.len();
/// The place of the video in a list with an entry per stream.
pub(crate) const VIDEO: usize = 0;

/// Before every packet: the newest pts of a stream without one.
pub(crate) const NEVER: Timestamp = Timestamp::from_hns(i64::MIN);

/// The heap bytes of every block of a ring, or of all rings on one drive, whoever still holds it:
/// a ring, its spill thread or a snapshot.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ram(Arc<AtomicU64>);

impl Ram {
    pub(crate) fn bytes(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

/// A block's buffer, counted in the ring's [`Ram`] until its last holder drops it.
struct Buffer {
    /// A boxed slice, not an `Arc<[u8]>`: see [`Block::new`].
    bytes: Box<[u8]>,
    ram: Ram,
}

impl Buffer {
    fn new(bytes: Box<[u8]>, ram: &Ram) -> Arc<Self> {
        ram.0.fetch_add(byte_len(bytes.len()), Ordering::AcqRel);
        Arc::new(Self { bytes, ram: ram.clone() })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.ram.0.fetch_sub(byte_len(self.bytes.len()), Ordering::AcqRel);
    }
}

/// A block's bytes in RAM: a window of `len` bytes from `start` of its buffer (`crate::arena`,
/// Alignment).
#[derive(Clone)]
pub(crate) struct Block {
    buf: Arc<Buffer>,
    start: usize,
    len: usize,
}

impl Block {
    /// A zeroed block. The ring opens it inside a push, under its lock (PL-01), so it takes the
    /// allocator's zeroed bytes as they are and only moves their pointer into the `Arc`: nothing
    /// is written here, and the pages come as the packets fill them. An `Arc<[u8]>` has to be
    /// filled or copied into when it is made: for SSD mode's 4 MiB block that took 0.55 ms
    /// collected from an iterator and 1.2 ms copied from a zeroed `Vec` in a release build, and
    /// 29 ms and 1 ms in a debug build, where the engine's lock-hold test then failed under
    /// load; this way it takes 10 µs in both.
    pub(crate) fn new(len: usize, align: usize, ram: &Ram) -> Self {
        let buf = Buffer::new(vec![0_u8; len + align - 1].into_boxed_slice(), ram);
        // A byte buffer always has an aligned offset; were there none, the unbuffered write of
        // this block fails and it stays in RAM (counted).
        let start = buf.bytes.as_ptr().align_offset(align);
        let start = if start < align { start } else { 0 };
        Self { buf, start, len }
    }

    pub(crate) fn of(data: &[u8], ram: &Ram) -> Self {
        Self { buf: Buffer::new(Box::from(data), ram), start: 0, len: data.len() }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.buf.bytes.get(self.start..self.start + self.len).unwrap_or_default()
    }

    /// The window, while nothing else shares the block.
    pub(crate) fn bytes_mut(&mut self) -> Option<&mut [u8]> {
        let window = self.start..self.start + self.len;
        Arc::get_mut(&mut self.buf)?.bytes.get_mut(window)
    }

    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    /// The heap bytes it holds, its alignment padding included.
    pub(crate) fn heap(&self) -> u64 {
        byte_len(self.buf.bytes.len())
    }

    pub(crate) fn is_shared(&mut self) -> bool {
        Arc::get_mut(&mut self.buf).is_none()
    }
}

/// What the ring knows of a block's packets: their records and the bounds of each stream (module
/// doc, Bounds).
pub(crate) struct Index {
    run: Run,
    /// Per stream, the pts of its first packet in this block; `None` without one.
    first: [Option<Timestamp>; STREAMS],
    /// Per stream, the pts of its newest packet in this block or any before it; [`NEVER`]
    /// without one.
    newest: [Timestamp; STREAMS],
    /// The bytes of its packets.
    payload: u64,
}

impl Index {
    /// The index of an empty block whose first packet will be at `base` and get the record number
    /// `first`, after blocks whose newest packets are `newest`.
    pub(crate) fn new(base: Timestamp, newest: [Timestamp; STREAMS], first: u64) -> Self {
        let run = Run { base, first, len: 0 };
        Self { run, first: [None; STREAMS], newest, payload: 0 }
    }

    /// The distance of a packet at `pts` from the block's base; `None` when it is too far away to
    /// join the block ([`Record`](crate::records::Record)).
    pub(crate) fn delta(&self, pts: Timestamp) -> Option<i32> {
        i32::try_from(pts.since(self.run.base).as_hns()).ok()
    }

    /// Counts the packet of `len` bytes at `pts` whose record is the next in the log.
    pub(crate) fn add(&mut self, stream: usize, pts: Timestamp, len: u32) {
        self.run.len += 1;
        if let (Some(first), Some(newest)) =
            (self.first.get_mut(stream), self.newest.get_mut(stream))
        {
            first.get_or_insert(pts);
            *newest = pts;
        }
        self.payload += u64::from(len);
    }

    pub(crate) fn run(&self) -> Run {
        self.run
    }

    pub(crate) fn payload(&self) -> u64 {
        self.payload
    }

    pub(crate) fn newest(&self) -> [Timestamp; STREAMS] {
        self.newest
    }

    /// The newest pts of `stream` in this block or any before it.
    pub(crate) fn newest_of(&self, stream: usize) -> Timestamp {
        self.newest.get(stream).copied().unwrap_or(NEVER)
    }

    /// The pts of the first packet of `stream` in this block.
    pub(crate) fn first_of(&self, stream: usize) -> Option<Timestamp> {
        self.first.get(stream).copied().flatten()
    }

    /// Whether every packet of this block, and of every block before it, is older than `pts`.
    pub(crate) fn is_before(&self, pts: Timestamp) -> bool {
        self.newest.iter().all(|newest| *newest < pts)
    }

    /// The pts of its first and last packets of any stream, `None` in a block without one.
    pub(crate) fn span(&self) -> Option<(Timestamp, Timestamp)> {
        let held = || self.first.iter().zip(self.newest).filter_map(|(f, n)| Some(((*f)?, n)));
        Some((held().map(|(first, _)| first).min()?, held().map(|(_, newest)| newest).max()?))
    }
}

pub(crate) const fn byte_len(len: usize) -> u64 {
    len as u64
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;
