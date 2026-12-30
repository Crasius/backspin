//! One block of the arena: its bytes, and the records of the packets in them.
//!
//! - **Bytes** ([`Block`]): a boxed buffer behind an `Arc`, so a snapshot and the spill thread
//!   share it without a copy.
//! - **Records** ([`Records`]): what each packet is, when it is and where it starts, 16 bytes
//!   apiece in the order the packets came, whatever their stream. They belong to the block: they
//!   come with it, leave with it and are shared with it, so an eviction and a snapshot touch
//!   blocks and never packets. They stay in RAM when the bytes go to the drive (`crate::spill`),
//!   so a clip knows its window without reading one.
//! - **Bounds.** Per stream the pts of its first packet in the block, and of its newest packet in
//!   this block or any before it. A stream's pts rise, so the second is sorted over the blocks:
//!   a binary search finds the block that holds a stream's time, and the records in it settle
//!   the packet. Each stream has its own, since the streams reach the ring at different times: a
//!   keyframe's sound may lie in the block before it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::snapshot::PacketKind;

/// The streams of the ring in merge order: video first, so it wins a tie in pts, then the
/// tracks in the order of [`AudioTrackKind::ALL`].
pub(crate) const STREAMS: usize = 1 + AudioTrackKind::ALL.len();
/// The place of the video in a list with an entry per stream.
pub(crate) const VIDEO: usize = 0;

/// Before every packet: the newest pts of a stream without one.
pub(crate) const NEVER: Timestamp = Timestamp::from_hns(i64::MIN);

/// The heap bytes of every block of one ring, whoever still holds it: the ring, the spill thread
/// or a snapshot.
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

/// One packet of a block. Its pts counts from the block's base, which 32 bits hold for 214
/// seconds either way: a packet further away starts the next block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record {
    /// Hundreds of nanoseconds since the block's base; negative for a packet that came after one
    /// of another stream with a later pts.
    delta: i32,
    /// Where its bytes start in the block; blocks are at most 16 MiB, jumbo packets start at 0.
    pub(crate) offset: u32,
    pub(crate) len: u32,
    pub(crate) kind: PacketKind,
}

/// The packets of one block (module doc, Records), as a snapshot shares them.
#[derive(Clone, Debug)]
pub(crate) struct Records {
    /// The pts of the first packet written into the block.
    base: Timestamp,
    list: Arc<Vec<Record>>,
}

impl Records {
    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = (Timestamp, &Record)> {
        self.list.iter().map(|record| (self.pts(record), record))
    }

    pub(crate) fn get(&self, index: usize) -> Option<(Timestamp, &Record)> {
        self.list.get(index).map(|record| (self.pts(record), record))
    }

    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    fn pts(&self, record: &Record) -> Timestamp {
        self.base + TimeSpan::from_hns(i64::from(record.delta))
    }
}

/// What the ring knows of a block's packets: their records and the bounds of each stream (module
/// doc, Bounds).
pub(crate) struct Index {
    records: Records,
    /// Per stream, the pts of its first packet in this block; `None` without one.
    first: [Option<Timestamp>; STREAMS],
    /// Per stream, the pts of its newest packet in this block or any before it; [`NEVER`]
    /// without one.
    newest: [Timestamp; STREAMS],
    /// The bytes of its packets.
    payload: u64,
}

impl Index {
    /// The index of an empty block whose first packet will be at `base`, after blocks whose
    /// newest packets are `newest`. `list` is empty and shared by nobody.
    pub(crate) fn new(base: Timestamp, newest: [Timestamp; STREAMS], list: RecordList) -> Self {
        let records = Records { base, list: list.0 };
        Self { records, first: [None; STREAMS], newest, payload: 0 }
    }

    /// Whether a packet at `pts` can join the block (see [`Record`]).
    pub(crate) fn reaches(&self, pts: Timestamp) -> bool {
        self.delta(pts).is_some()
    }

    /// Adds the packet at `offset`; the caller made sure that it [`Index::reaches`] `pts` and
    /// that no snapshot shares the block.
    pub(crate) fn push(&mut self, kind: PacketKind, pts: Timestamp, offset: u32, len: u32) {
        let delta = self.delta(pts).expect("a packet out of the block's reach opens the next one");
        let list = Arc::get_mut(&mut self.records.list);
        let list = list.expect("an open head block's records belong to the arena alone");
        list.push(Record { delta, offset, len, kind });
        let stream = kind.stream();
        if let (Some(first), Some(newest)) =
            (self.first.get_mut(stream), self.newest.get_mut(stream))
        {
            first.get_or_insert(pts);
            *newest = pts;
        }
        self.payload += u64::from(len);
    }

    pub(crate) fn records(&self) -> &Records {
        &self.records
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
        let times = || self.records.iter().map(|(pts, _)| pts);
        Some((times().min()?, times().max()?))
    }

    /// Forgets its packets, whose bytes left the ring (`crate::spill`, The limit); how many they
    /// were. The bounds of the streams stay for the blocks after it.
    pub(crate) fn forget(&mut self) -> u64 {
        let packets = byte_len(self.records.len());
        if let Some(list) = Arc::get_mut(&mut self.records.list) {
            list.clear();
        } else {
            self.records.list = Arc::default();
        }
        self.first = [None; STREAMS];
        self.payload = 0;
        packets
    }

    /// The list for the next block, unless a snapshot still reads it.
    pub(crate) fn into_list(self) -> Option<RecordList> {
        let mut list = self.records.list;
        Arc::get_mut(&mut list)?.clear();
        Some(RecordList(list))
    }

    fn delta(&self, pts: Timestamp) -> Option<i32> {
        i32::try_from(pts.since(self.records.base).as_hns()).ok()
    }
}

/// An empty record list with its room, recycled with the blocks (`crate::arena`, Pool).
pub(crate) struct RecordList(Arc<Vec<Record>>);

impl RecordList {
    /// Room for the packets of a block like the last one, which held `packets`, and an eighth
    /// more; a block with more of them grows its list once.
    pub(crate) fn sized_like(packets: usize) -> Self {
        Self(Arc::new(Vec::with_capacity(packets + packets / 8 + 8)))
    }
}

pub(crate) fn byte_len(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "block_tests.rs"]
mod tests;
