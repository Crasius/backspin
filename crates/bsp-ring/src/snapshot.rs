//! A snapshot: the packets of one clip window with shared references to their blocks, so a clip
//! writer on another thread reads them while the ring keeps recording. Creating one shares the
//! window's blocks and their packets' records (`crate::records`) and copies no packet bytes: a
//! block at either end may hold packets outside the window, which every method here leaves out.
//!
//! - **Blocks.** A block in RAM is shared by reference count; a block in the ring file (SSD mode,
//!   `crate::spill`) by its slot, which the snapshot holds until it is dropped, so the ring never
//!   writes another block over it.
//! - **Reading** ([`PacketReader`]). [`Snapshot::iter`] lists the packets in pts order; a reader
//!   lends each one's bytes: straight from a block in RAM, or from one of [`READ_CACHE`] buffers
//!   it reads whole disk blocks into, the least recently used one taken for the next. A clip
//!   writer asks in half-second slots, video then audio (`bsp_media`'s writer), which stay within
//!   two or three neighbouring blocks, so each block is read about once, and RAM holds at most
//!   [`READ_CACHE`] blocks of the clip, whatever its length.

use std::fmt;
use std::io;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;
use bsp_model::units::ByteSize;

use crate::arena::{Shared, SharedBlock, Window};
use crate::block::STREAMS;
use crate::records::{Chunks, Record};
use crate::ring::FrameKind;
use crate::spill::{DiskAccess, SPILL_ALIGN};

/// The disk blocks a [`PacketReader`] keeps in RAM (module doc, Reading).
pub const READ_CACHE: usize = 3;

/// Which stream a packet belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PacketKind {
    Video(FrameKind),
    Audio(AudioTrackKind),
}

impl PacketKind {
    /// Its place in a list with an entry per stream (`crate::block`, STREAMS).
    pub(crate) const fn stream(self) -> usize {
        match self {
            Self::Video(_) => 0,
            Self::Audio(AudioTrackKind::Game) => 1,
            Self::Audio(AudioTrackKind::System) => 2,
            Self::Audio(AudioTrackKind::Microphone) => 3,
        }
    }
}

/// One packet of a snapshot; [`PacketReader::data`] lends its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotPacket {
    pub kind: PacketKind,
    pub pts: Timestamp,
    /// Its length in bytes.
    pub len: u32,
    /// The snapshot's block it lies in, and where it starts there.
    block: u32,
    offset: u32,
}

/// The packets of a clip window: video from a keyframe, audio of the same window. Holding it
/// keeps its blocks alive; dropping it frees the ones the ring has evicted meanwhile.
pub struct Snapshot {
    blocks: Vec<SharedBlock>,
    /// The records of their packets.
    records: Chunks,
    start: Timestamp,
    end: Timestamp,
    /// How to read its disk blocks; `None` in memory mode.
    disk: Option<DiskAccess>,
}

impl Snapshot {
    /// The packets of `window` from `start` on, the pts of a keyframe in it.
    pub(crate) fn new(window: Window, start: Timestamp, disk: Option<DiskAccess>) -> Self {
        let Window { blocks, records, end } = window;
        Self { blocks, records, start, end, disk }
    }

    /// The pts of the keyframe the snapshot starts with.
    pub fn start(&self) -> Timestamp {
        self.start
    }

    /// The pts of its last packet of any stream.
    pub fn end(&self) -> Timestamp {
        self.end
    }

    /// How many packets it holds. Counts them.
    pub fn packet_count(&self) -> usize {
        self.records().count()
    }

    /// The packet bytes of the snapshot. Sums them.
    pub fn bytes(&self) -> ByteSize {
        ByteSize::from_bytes(self.records().map(|record| u64::from(record.len)).sum())
    }

    /// Every packet in pts order; video before audio at equal pts, then the tracks in the order
    /// of [`AudioTrackKind::ALL`].
    pub fn iter(&self) -> Packets<'_> {
        let mut packets = Packets {
            snapshot: self,
            streams: std::array::from_fn(Cursor::new),
            left: self.packet_count(),
        };
        for cursor in &mut packets.streams {
            cursor.advance(self);
        }
        packets
    }

    /// A reader of its packets' bytes (module doc, Reading).
    pub fn reader(&self) -> PacketReader<'_> {
        PacketReader { snapshot: self, cache: Vec::new(), uses: 0 }
    }

    /// The records of its packets in the order they came.
    fn records(&self) -> impl Iterator<Item = &Record> {
        let window = self.start..=self.end;
        let all = self.blocks.iter().flat_map(|block| self.records.of(block.run));
        all.filter(move |(pts, _)| window.contains(pts)).map(|(_, record)| record)
    }

    fn block(&self, index: u32) -> Option<&Shared> {
        let index = usize::try_from(index).ok()?;
        self.blocks.get(index).map(|block| &block.bytes)
    }
}

/// Gives the snapshot's slots back to the ring (module doc, Blocks).
impl Drop for Snapshot {
    fn drop(&mut self) {
        let Some(disk) = &self.disk else { return };
        for block in &self.blocks {
            if let Shared::Disk { slot, .. } = block.bytes {
                disk.readers.release(slot);
            }
        }
    }
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("packets", &self.packet_count())
            .field("blocks", &self.blocks.len())
            .field("on_disk", &self.disk.is_some())
            .finish_non_exhaustive()
    }
}

impl<'a> IntoIterator for &'a Snapshot {
    type Item = SnapshotPacket;
    type IntoIter = Packets<'a>;

    fn into_iter(self) -> Packets<'a> {
        self.iter()
    }
}

/// The packets of one stream of a snapshot, in pts order.
#[derive(Clone, Copy, Debug)]
struct Cursor {
    stream: usize,
    /// Where the records after `next` begin: the block and the record in it.
    block: usize,
    record: u64,
    next: Option<SnapshotPacket>,
}

impl Cursor {
    /// Before the stream's first packet.
    const fn new(stream: usize) -> Self {
        Self { stream, block: 0, record: 0, next: None }
    }

    /// Takes the stream's next packet inside the snapshot's window; `None` after its last.
    fn advance(&mut self, snapshot: &Snapshot) {
        self.next = None;
        while let Some(shared) = snapshot.blocks.get(self.block) {
            while let Some((pts, record)) = snapshot.records.get(&shared.run, self.record) {
                self.record += 1;
                if record.kind.stream() != self.stream || pts < snapshot.start {
                    continue;
                }
                if pts > snapshot.end {
                    // Its pts rise: the rest lies past the window too.
                    self.block = snapshot.blocks.len();
                    return;
                }
                let Ok(block) = u32::try_from(self.block) else { return };
                let Record { kind, len, offset, .. } = *record;
                self.next = Some(SnapshotPacket { kind, pts, len, block, offset });
                return;
            }
            self.block += 1;
            self.record = 0;
        }
    }
}

/// The packets of a [`Snapshot`] in pts order, merged from its streams.
pub struct Packets<'a> {
    snapshot: &'a Snapshot,
    streams: [Cursor; STREAMS],
    left: usize,
}

impl Iterator for Packets<'_> {
    type Item = SnapshotPacket;

    fn next(&mut self) -> Option<SnapshotPacket> {
        // The first of the streams with the oldest packet, so video wins a tie.
        let waiting = self.streams.iter_mut().filter(|cursor| cursor.next.is_some());
        let cursor = waiting.min_by_key(|cursor| cursor.next.map(|packet| packet.pts))?;
        let packet = cursor.next?;
        cursor.advance(self.snapshot);
        self.left = self.left.saturating_sub(1);
        Some(packet)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl ExactSizeIterator for Packets<'_> {}

/// One disk block read into RAM.
struct Cached {
    /// Its place in the snapshot; `None` after a failed read.
    block: Option<u32>,
    buf: Vec<u8>,
    /// The aligned window's start in `buf`.
    start: usize,
    /// The reader's use counter at its last use.
    used_at: u64,
}

impl Cached {
    fn window(&self, len: usize) -> &[u8] {
        self.buf.get(self.start..self.start + len).unwrap_or_default()
    }
}

/// Lends the bytes of a snapshot's packets (module doc, Reading).
pub struct PacketReader<'a> {
    snapshot: &'a Snapshot,
    cache: Vec<Cached>,
    uses: u64,
}

impl PacketReader<'_> {
    /// The bytes of `packet`, one of the snapshot's; an error when its disk block cannot be read.
    pub fn data(&mut self, packet: &SnapshotPacket) -> io::Result<&[u8]> {
        let start = usize::try_from(packet.offset).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::try_from(packet.len).unwrap_or(usize::MAX));
        let block = self.snapshot.block(packet.block);
        let bytes = match block {
            Some(Shared::Ram(block)) => block.bytes(),
            Some(&Shared::Disk { slot, used }) => self.read_block(packet.block, slot, used)?,
            None => &[],
        };
        bytes.get(start..end).ok_or_else(|| io::Error::other("a packet outside its snapshot"))
    }

    /// The snapshot's block `block` from `slot`, read unless a cache buffer holds it.
    fn read_block(&mut self, block: u32, slot: u32, used: usize) -> io::Result<&[u8]> {
        let disk = self.snapshot.disk.as_ref().ok_or_else(|| io::Error::other("no ring file"))?;
        self.uses += 1;
        let stamp = self.uses;
        let len = used.next_multiple_of(SPILL_ALIGN).min(disk.block_size);
        let hit = self.cache.iter().position(|cached| cached.block == Some(block));
        let index = if let Some(index) = hit {
            index
        } else {
            let index = self.victim(disk.block_size);
            let cached = self.cache.get_mut(index).ok_or_else(|| io::Error::other("cache"))?;
            cached.block = None;
            let window = cached.buf.get_mut(cached.start..cached.start + len);
            let window = window.ok_or_else(|| io::Error::other("a block past its buffer"))?;
            disk.store.read(slot, window)?;
            cached.block = Some(block);
            index
        };
        let cached = self.cache.get_mut(index).ok_or_else(|| io::Error::other("cache"))?;
        cached.used_at = stamp;
        Ok(cached.window(used))
    }

    /// The buffer for the next read: a new one while fewer than [`READ_CACHE`] exist, else the
    /// least recently used.
    fn victim(&mut self, block_size: usize) -> usize {
        if self.cache.len() < READ_CACHE {
            let buf = vec![0_u8; block_size + SPILL_ALIGN - 1];
            let start = buf.as_ptr().align_offset(SPILL_ALIGN);
            let start = if start < SPILL_ALIGN { start } else { 0 };
            self.cache.push(Cached { block: None, buf, start, used_at: 0 });
            return self.cache.len() - 1;
        }
        let oldest = self.cache.iter().enumerate().min_by_key(|(_, cached)| cached.used_at);
        oldest.map_or(0, |(index, _)| index)
    }
}
