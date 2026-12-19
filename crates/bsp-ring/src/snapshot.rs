//! A snapshot: the packets of one clip window with shared references to their blocks, so a clip
//! writer on another thread reads them while the ring keeps recording. Creating one copies the
//! window's packet records (a few thousand entries per minute), never the packet bytes.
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

use crate::arena::{Location, Shared};
use crate::ring::{FrameKind, PacketRecord, TRACKS};
use crate::spill::{DiskAccess, SPILL_ALIGN};

/// The disk blocks a [`PacketReader`] keeps in RAM (module doc, Reading).
pub const READ_CACHE: usize = 3;

/// Which stream a packet belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PacketKind {
    Video(FrameKind),
    Audio(AudioTrackKind),
}

/// One packet of a snapshot; [`PacketReader::data`] lends its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotPacket {
    pub kind: PacketKind,
    pub pts: Timestamp,
    /// Its length in bytes.
    pub len: u32,
    at: Location,
}

/// The packets of a clip window: video from a keyframe, audio of the same window. Holding it
/// keeps its blocks alive; dropping it frees the ones the ring has evicted meanwhile.
pub struct Snapshot {
    blocks: Vec<Shared>,
    /// The sequence number of `blocks[0]`.
    first_seq: u64,
    video: Vec<PacketRecord>,
    audio: [Vec<PacketRecord>; TRACKS],
    start: Timestamp,
    end: Timestamp,
    /// How to read its disk blocks; `None` in memory mode.
    disk: Option<DiskAccess>,
}

/// Streams in merge order: video first, so it wins a tie in pts, then the tracks.
const STREAMS: usize = 1 + TRACKS;

impl Snapshot {
    /// `start` is the pts of the keyframe `video` begins with.
    pub(crate) fn new(
        blocks: Vec<Shared>,
        first_seq: u64,
        video: Vec<PacketRecord>,
        audio: [Vec<PacketRecord>; TRACKS],
        start: Timestamp,
        disk: Option<DiskAccess>,
    ) -> Self {
        let mut snapshot = Self { blocks, first_seq, video, audio, start, end: start, disk };
        let last = snapshot.streams().filter_map(<[PacketRecord]>::last).map(|r| r.pts).max();
        snapshot.end = last.unwrap_or(start);
        snapshot
    }

    /// The pts of the keyframe the snapshot starts with.
    pub fn start(&self) -> Timestamp {
        self.start
    }

    /// The pts of its last packet of any stream.
    pub fn end(&self) -> Timestamp {
        self.end
    }

    pub fn packet_count(&self) -> usize {
        self.streams().map(<[PacketRecord]>::len).sum()
    }

    /// The packet bytes of the snapshot.
    pub fn bytes(&self) -> ByteSize {
        let bytes = self.streams().flatten().map(|r| u64::from(r.len)).sum();
        ByteSize::from_bytes(bytes)
    }

    /// Every packet in pts order; video before audio at equal pts, then the tracks in the order
    /// of [`AudioTrackKind::ALL`].
    pub fn iter(&self) -> Packets<'_> {
        Packets { snapshot: self, next: [0; STREAMS] }
    }

    /// A reader of its packets' bytes (module doc, Reading).
    pub fn reader(&self) -> PacketReader<'_> {
        PacketReader { snapshot: self, cache: Vec::new(), uses: 0 }
    }

    fn stream(&self, index: usize) -> &[PacketRecord] {
        match index.checked_sub(1) {
            None => &self.video,
            Some(track) => self.audio.get(track).map_or(&[], Vec::as_slice),
        }
    }

    fn streams(&self) -> impl Iterator<Item = &[PacketRecord]> {
        (0..STREAMS).map(|index| self.stream(index))
    }

    fn block(&self, seq: u64) -> Option<&Shared> {
        let index = usize::try_from(seq.checked_sub(self.first_seq)?).ok()?;
        self.blocks.get(index)
    }
}

/// Gives the snapshot's slots back to the ring (module doc, Blocks).
impl Drop for Snapshot {
    fn drop(&mut self) {
        let Some(disk) = &self.disk else { return };
        for block in &self.blocks {
            if let Shared::Disk { slot, .. } = block {
                disk.readers.release(*slot);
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

/// The packets of a [`Snapshot`] in pts order, merged from its streams.
pub struct Packets<'a> {
    snapshot: &'a Snapshot,
    /// The next record per stream.
    next: [usize; STREAMS],
}

impl Iterator for Packets<'_> {
    type Item = SnapshotPacket;

    fn next(&mut self) -> Option<SnapshotPacket> {
        let snapshot = self.snapshot;
        let mut best: Option<(usize, &PacketRecord)> = None;
        for (stream, &position) in self.next.iter().enumerate() {
            let Some(record) = snapshot.stream(stream).get(position) else { continue };
            if best.is_none_or(|(_, chosen)| record.pts < chosen.pts) {
                best = Some((stream, record));
            }
        }
        let (stream, record) = best?;
        if let Some(position) = self.next.get_mut(stream) {
            *position += 1;
        }
        let kind = match stream.checked_sub(1).and_then(|t| AudioTrackKind::ALL.get(t)) {
            None => PacketKind::Video(record.frame),
            Some(&track) => PacketKind::Audio(track),
        };
        Some(SnapshotPacket { kind, pts: record.pts, len: record.len, at: record.at })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let consumed: usize = self.next.iter().sum();
        let left = self.snapshot.packet_count().saturating_sub(consumed);
        (left, Some(left))
    }
}

impl ExactSizeIterator for Packets<'_> {}

/// One disk block read into RAM.
struct Cached {
    /// Its sequence number; `None` after a failed read.
    seq: Option<u64>,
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
        let start = usize::try_from(packet.at.offset).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::try_from(packet.len).unwrap_or(usize::MAX));
        let block = self.snapshot.block(packet.at.seq);
        let bytes = match block {
            Some(Shared::Ram(block)) => block.bytes(),
            Some(&Shared::Disk { slot, used }) => self.read_block(packet.at.seq, slot, used)?,
            None => &[],
        };
        bytes.get(start..end).ok_or_else(|| io::Error::other("a packet outside its snapshot"))
    }

    /// Block `seq` from `slot`, read unless a cache buffer holds it.
    fn read_block(&mut self, seq: u64, slot: u32, used: usize) -> io::Result<&[u8]> {
        let disk = self.snapshot.disk.as_ref().ok_or_else(|| io::Error::other("no ring file"))?;
        self.uses += 1;
        let stamp = self.uses;
        let len = used.next_multiple_of(SPILL_ALIGN).min(disk.block_size);
        let hit = self.cache.iter().position(|cached| cached.seq == Some(seq));
        let index = if let Some(index) = hit {
            index
        } else {
            let index = self.victim(disk.block_size);
            let cached = self.cache.get_mut(index).ok_or_else(|| io::Error::other("cache"))?;
            cached.seq = None;
            let window = cached.buf.get_mut(cached.start..cached.start + len);
            let window = window.ok_or_else(|| io::Error::other("a block past its buffer"))?;
            disk.store.read(slot, window)?;
            cached.seq = Some(seq);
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
            self.cache.push(Cached { seq: None, buf, start, used_at: 0 });
            return self.cache.len() - 1;
        }
        let oldest = self.cache.iter().enumerate().min_by_key(|(_, cached)| cached.used_at);
        oldest.map_or(0, |(index, _)| index)
    }
}
