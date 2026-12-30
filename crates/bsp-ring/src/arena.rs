//! The byte arena under the ring: fixed-size, reference-counted blocks in write order, recycled
//! through a pool, and in SSD mode handed to the spill thread once closed (`crate::spill`).
//!
//! Packets are appended to the newest block (the head), and their records to the ring's log
//! (`crate::records`). A packet never spans two blocks: one that does not fit the rest of the head,
//! or lies too far from its base in time, starts a fresh block, and one larger than a block gets
//! a block of exactly its size (a jumbo block, counted, never pooled). The ring frees a block
//! once every packet in it is older than the ring's oldest keyframe. Only the head is ever
//! written, and only while the arena owns it alone; sharing the head closes it.
//!
//! - **Where a block lives** ([`Stored`]). In memory mode every block stays in RAM. In SSD mode
//!   the head is in RAM; when the next block opens, the closed one goes to the spill thread
//!   (`Writing`: still readable in RAM), and once its write is done it lives only in its slot
//!   (`Disk`) and its RAM goes back to the pool. A jumbo block stays in RAM, and so does a block
//!   that waits for the disk (`crate::spill`, The limit).
//! - **Budget and RAM.** The budget counts every block in use, wherever it lives (`in_use`); the
//!   RAM the arena holds is the blocks in RAM or being written (`ram`, a block the ring evicted
//!   while it was written included until its write is done) plus the pool.
//! - **Pool.** A freed block is pooled while RAM plus pool stays within the keep limit: the budget
//!   plus one block in memory mode, [`SSD_RAM_BLOCKS`] blocks in SSD mode. So after the first fill
//!   a push takes a pooled block instead of allocating (RS-ENG-02). A block that a
//!   [`crate::Snapshot`] still shares when it is freed is not pooled: the ring drops its
//!   reference, the snapshot frees it, and the arena allocates a replacement when it next needs
//!   one (`blocks_held` counts these).
//! - **Alignment.** In SSD mode a block's window starts on [`SPILL_ALIGN`] bytes of its buffer
//!   (`crate::spill`, Alignment), which costs at most that much per block.

use std::collections::VecDeque;

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use crate::block::{Block, Index, NEVER, Ram, STREAMS, byte_len};
use crate::records::{Chunks, Log, Record, Run};
use crate::ring::CutGap;
use crate::snapshot::PacketKind;
use crate::spill::{
    DiskAccess, NotQueued, RamLimit, SPILL_ALIGN, SPILL_QUEUE, Spill, SpillDone, spill_slots,
};

/// Upper bound of block slots reserved up front: 1 TiB of 16 MiB blocks. A larger budget still
/// works; its slot vectors then grow during the first fill.
const MAX_RESERVED_SLOTS: u64 = 65_536;
/// The RAM blocks SSD mode keeps at most (module doc, Pool): the head, a full spill queue, the
/// block under the spill thread's write and one spare.
const SSD_RAM_BLOCKS: u64 = SPILL_QUEUE as u64 + 3;

/// The RAM a clip leaves for the ring at the limit (`crate::spill`, The limit): the blocks SSD
/// mode works with while its drive keeps up.
const LIVE_BLOCKS: u64 = SSD_RAM_BLOCKS;
/// The blocks handed over per block that closes: the closed one, and one the drive did not take
/// or failed to write before (`crate::spill`, The limit).
const HAND_OVERS: usize = 2;

/// Where a block in use keeps its bytes (module doc, Where a block lives).
enum Stored {
    /// In RAM: the head, a block of a jumbo packet, or in SSD mode a closed one that waits for
    /// the drive.
    Ram { block: Block },
    /// Handed to the spill thread for `slot`; the ring keeps a reference until the write is done.
    Writing { block: Block, slot: u32 },
    /// In `slot` of the ring file only.
    Disk { slot: u32 },
}

struct Entry {
    /// Its number since the ring was made.
    seq: u64,
    stored: Stored,
    /// The packets in it.
    index: Index,
    /// Bytes written into it.
    used: usize,
    /// What it counts against the budget: the block size, or a jumbo block's length.
    size: u64,
}

/// A block as a snapshot shares it: its bytes and its packets.
pub(crate) struct SharedBlock {
    pub(crate) bytes: Shared,
    pub(crate) run: Run,
}

/// The bytes of a shared block.
pub(crate) enum Shared {
    Ram(Block),
    /// Read from `slot` of the ring file; `used` bytes hold packets.
    Disk {
        slot: u32,
        used: usize,
    },
}

/// The blocks that hold a window of the ring, as a snapshot shares them.
pub(crate) struct Window {
    pub(crate) blocks: Vec<SharedBlock>,
    /// Their packets' records.
    pub(crate) records: Chunks,
    /// The pts of its last packet of any stream.
    pub(crate) end: Timestamp,
}

/// The packets of blocks given up at the RAM limit: the pts of the first and of the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lost {
    pub(crate) from: Timestamp,
    pub(crate) to: Timestamp,
}

/// The arena's counters (`crate::RingStats` names them).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub(crate) blocks_allocated: u64,
    pub(crate) jumbo_blocks: u64,
    pub(crate) blocks_held: u64,
    pub(crate) blocks_spilled: u64,
    pub(crate) blocks_kept_in_ram: u64,
    pub(crate) slots_exhausted: u64,
    pub(crate) spill_failures: u64,
    pub(crate) blocks_given_up: u64,
    pub(crate) cuts_refused: u64,
    pub(crate) packets_given_up: u64,
    pub(crate) spill_write_total: TimeSpan,
    pub(crate) spill_write_max: TimeSpan,
}

pub(crate) struct Arena {
    block_size: usize,
    /// The window alignment: 1 in memory mode, [`SPILL_ALIGN`] in SSD mode.
    align: usize,
    /// Blocks in use, oldest first, so their numbers rise. Each counts at least a block against
    /// the budget, which bounds them.
    entries: VecDeque<Entry>,
    /// The number of the next block.
    next_seq: u64,
    /// The head takes no more packets: a snapshot shares it or it is a jumbo block.
    head_closed: bool,
    pool: Vec<Block>,
    /// The records of the packets of all entries, one block's behind the other's.
    records: Log,
    /// The packet bytes of the blocks in use.
    payload: u64,
    /// Budget bytes of the blocks in use, wherever they live.
    in_use: u64,
    /// Heap bytes of the blocks in use that are in RAM (stored or being written).
    ram: u64,
    pooled: u64,
    /// The pool keeps a freed block only while RAM plus pool stays within this (module doc).
    keep_limit: u64,
    spill: Option<Spill>,
    /// The closed blocks the drive has not taken, oldest first, by their sequence numbers: blocks
    /// in RAM, so at most the RAM limit's. One that leaves the ring or is given up leaves it too.
    waiting: VecDeque<u64>,
    /// Every block in RAM, whoever holds it; in SSD mode the blocks of every ring of the drive.
    total: Ram,
    /// The most RAM all of them may hold; `None` in memory mode, whose budget bounds it.
    limit: Option<u64>,
    pub(crate) counts: Counts,
}

impl Arena {
    /// Memory mode without `spill`, SSD mode with it and the RAM the rings of its drive may take.
    pub(crate) fn new(block_size: usize, budget: u64, spill: Option<(Spill, RamLimit)>) -> Self {
        let block = byte_len(block_size).max(1);
        let slots = (budget / block).saturating_add(2).min(MAX_RESERVED_SLOTS);
        let slots = usize::try_from(slots).unwrap_or(0);
        let (spill, total, limit) = match spill {
            Some((spill, RamLimit { ram, limit })) => (Some(spill), ram, Some(limit)),
            None => (None, Ram::default(), None),
        };
        let (align, keep_limit, pool) = if let Some(limit) = limit {
            let heap = block + byte_len(SPILL_ALIGN - 1);
            // Blocks given up go to the pool too: at most all the RAM the limit allows.
            (SPILL_ALIGN, heap.saturating_mul(SSD_RAM_BLOCKS), limit / heap + 1)
        } else {
            (1, budget.saturating_add(block), u64::try_from(slots).unwrap_or(0))
        };
        Self {
            block_size,
            align,
            entries: VecDeque::with_capacity(slots),
            next_seq: 0,
            head_closed: false,
            pool: Vec::with_capacity(usize::try_from(pool).unwrap_or(0)),
            records: Log::default(),
            payload: 0,
            in_use: 0,
            ram: 0,
            pooled: 0,
            keep_limit,
            spill,
            waiting: VecDeque::with_capacity(usize::try_from(pool).unwrap_or(0)),
            total,
            limit,
            counts: Counts::default(),
        }
    }

    pub(crate) fn block_size(&self) -> usize {
        self.block_size
    }

    /// Makes room for the records of `packets` (`crate::records`, Bound).
    pub(crate) fn reserve_records(&mut self, packets: u64) {
        self.records.reserve(packets);
    }

    /// Takes another budget, after the ring evicted down to it (`ReplayRing::set_limits`). Room
    /// for its blocks is reserved here, so no later push grows a vector. Memory mode: the pool
    /// keeps what the new keep limit allows and the rest comes back for the caller to free.
    /// SSD mode: the spill gets the slots of a larger budget; its RAM limit does not change.
    pub(crate) fn set_budget(&mut self, budget: u64) -> Vec<Block> {
        let block = byte_len(self.block_size).max(1);
        let slots = (budget / block).saturating_add(2).min(MAX_RESERVED_SLOTS);
        let slots = usize::try_from(slots).unwrap_or(0);
        self.entries.reserve(slots.saturating_sub(self.entries.len()));
        if let Some(spill) = self.spill.as_mut() {
            spill.grow(spill_slots(ByteSize::from_bytes(budget), ByteSize::from_bytes(block)));
            return Vec::new();
        }
        self.keep_limit = budget.saturating_add(block);
        self.pool.reserve(slots.saturating_sub(self.pool.len()));
        let mut released = Vec::new();
        while self.ram + self.pooled > self.keep_limit
            && let Some(block) = self.pool.pop()
        {
            self.pooled -= block.heap();
            released.push(block);
        }
        released
    }

    /// Budget bytes of the blocks that hold live packets (the head included), wherever they live.
    pub(crate) fn in_use(&self) -> u64 {
        self.in_use
    }

    /// Heap bytes of every block the arena holds in RAM: in use plus pooled.
    pub(crate) fn memory(&self) -> u64 {
        self.ram + self.pooled
    }

    /// The packet bytes of the blocks in use.
    pub(crate) fn payload(&self) -> u64 {
        self.payload
    }

    /// The newest pts of `stream`; [`NEVER`] without one.
    pub(crate) fn newest_of(&self, stream: usize) -> Timestamp {
        self.entries.back().map_or(NEVER, |head| head.index.newest_of(stream))
    }

    /// What snapshots need to read disk blocks; `None` in memory mode.
    pub(crate) fn disk_access(&self) -> Option<DiskAccess> {
        self.spill.as_ref().map(|spill| spill.access().clone())
    }

    /// What a packet of `len` bytes at `pts` needs beyond the RAM limit; 0 when it finds room. A
    /// packet with a block of its own takes the pool's bytes ([`Arena::open_jumbo`]), any other
    /// one of its blocks.
    pub(crate) fn short_of(&self, pts: Timestamp, len: usize) -> u64 {
        let Some(limit) = self.limit else { return 0 };
        let is_jumbo = len > self.block_size;
        if !is_jumbo && (self.head_takes(pts, len) || !self.pool.is_empty()) {
            return 0;
        }
        let block = if is_jumbo { len } else { self.block_size + self.align - 1 };
        let held = self.total.bytes().saturating_sub(self.pooled);
        (held + byte_len(block)).saturating_sub(limit)
    }

    /// The RAM that giving up every block that may be given up frees.
    pub(crate) fn reclaimable(&mut self) -> u64 {
        (0..self.closed()).filter_map(|index| self.may_give_up(index)).sum()
    }

    /// Gives up the oldest block in RAM that is neither the head, nor under a write, nor shared
    /// with a snapshot, and with it every such block after it whose packets are all older than
    /// the first keyframe after it, which `next_key` finds: they are of no use without it. `None`
    /// when there is no such block.
    pub(crate) fn give_up(
        &mut self,
        next_key: impl Fn(Timestamp) -> Option<Timestamp>,
    ) -> Option<Lost> {
        let mut at = (0..self.closed()).find(|&index| self.may_give_up(index).is_some())?;
        let mut lost = self.drop_block(at)?;
        let key = next_key(lost.to);
        let depends = |entry: &Entry| key.is_none_or(|key| entry.index.is_before(key));
        while at < self.closed() && self.entries.get(at).is_some_and(depends) {
            if self.may_give_up(at).is_some()
                && let Some(more) = self.drop_block(at)
            {
                lost.from = lost.from.min(more.from);
                lost.to = lost.to.max(more.to);
            } else {
                at += 1;
            }
        }
        self.trim_records();
        Some(lost)
    }

    /// Forgets the records from before the oldest block.
    fn trim_records(&mut self) {
        let first = self.entries.front().map(|entry| entry.index.run().first);
        self.records.release_before(first.unwrap_or(self.records.next()));
    }

    /// The blocks before the head.
    fn closed(&self) -> usize {
        self.entries.len().saturating_sub(1)
    }

    /// The RAM that giving up the block at `index` frees; `None` when nobody may: a snapshot
    /// reads it, the drive writes it, or its bytes are gone from RAM.
    fn may_give_up(&mut self, index: usize) -> Option<u64> {
        match &mut self.entries.get_mut(index)?.stored {
            Stored::Ram { block } => (!block.is_shared()).then(|| block.heap()),
            Stored::Writing { .. } | Stored::Disk { .. } => None,
        }
    }

    /// Takes the block at `index`, which may be given up, out of the ring; its RAM goes to the
    /// pool, for the packet that needs it.
    fn drop_block(&mut self, index: usize) -> Option<Lost> {
        let (from, to) = self.entries.get(index)?.index.span()?;
        let Entry { stored: Stored::Ram { block }, seq, index, size, .. } =
            self.entries.remove(index)?
        else {
            return None;
        };
        self.payload -= index.payload();
        self.counts.packets_given_up += index.run().len;
        self.counts.blocks_given_up += 1;
        self.in_use = self.in_use.saturating_sub(size);
        self.ram = self.ram.saturating_sub(block.heap());
        if block.len() == self.block_size {
            self.pooled += block.heap();
            self.pool.push(block);
        }
        self.forget_waiting(seq);
        Some(Lost { from, to })
    }

    /// The block `seq` left RAM without the drive.
    fn forget_waiting(&mut self, seq: u64) {
        if let Some(at) = self.waiting.iter().position(|waiting| *waiting == seq) {
            self.waiting.remove(at);
        }
    }

    /// Frees the pooled blocks; `false` when there was none.
    pub(crate) fn empty_pool(&mut self) -> bool {
        self.pooled = 0;
        self.pool.drain(..).count() > 0
    }

    /// Whether the rings of this drive hold more than half the RAM they may.
    pub(crate) fn is_past_half(&self) -> bool {
        self.limit.is_some_and(|limit| self.total.bytes() > limit / 2)
    }

    /// Whether a snapshot of the blocks `first..=last` leaves the ring enough RAM to go on at the
    /// limit: what no give-up can free (the head, the blocks snapshots share, those under a write
    /// and these) and the rest of the [`LIVE_BLOCKS`] stay within it. A block under a write is no
    /// live one here: the drive that brought the ring to its limit may never finish it.
    fn admits(&mut self, first: usize, last: usize) -> bool {
        let (Some(limit), true) = (self.limit, self.spill.is_some()) else { return true };
        let block = byte_len(self.block_size + self.align - 1);
        // While the drive keeps up, RAM holds a few blocks and no look at them is needed.
        if self.total.bytes() + LIVE_BLOCKS * block <= limit {
            return true;
        }
        let head = self.closed();
        let free: u64 =
            (0..first).chain(last + 1..head).filter_map(|index| self.may_give_up(index)).sum();
        let kept = self.total.bytes().saturating_sub(self.pooled + free);
        // The head goes on taking packets unless this snapshot shares it.
        let live = u64::from(last < head);
        kept + (LIVE_BLOCKS - live) * block <= limit
    }

    fn index_of(&self, seq: u64) -> Option<usize> {
        self.entries.binary_search_by_key(&seq, |entry| entry.seq).ok()
    }

    /// Copies the packet `data` into the arena.
    pub(crate) fn write(&mut self, kind: PacketKind, pts: Timestamp, data: &[u8]) {
        let offset = if data.len() > self.block_size {
            self.open_jumbo(pts, data);
            0
        } else {
            if !self.head_takes(pts, data.len()) {
                self.open_block(pts);
            }
            self.append(data)
        };
        let offset = u32::try_from(offset).expect("offsets stay below the block size of 16 MiB");
        let len = u32::try_from(data.len()).expect("the ring takes no packet above 4 GiB");
        let head = self.entries.back_mut().expect("the packet's block was just written");
        let delta = head.index.delta(pts);
        let delta = delta.expect("a packet out of the block's reach opens the next one");
        self.records.push(Record { delta, offset, len, kind });
        head.index.add(kind.stream(), pts, len);
        self.payload += u64::from(len);
    }

    /// Copies `data` to the end of the head, which has room for it; where it starts there.
    fn append(&mut self, data: &[u8]) -> usize {
        let head = self.entries.back_mut();
        let offset = head.as_ref().map_or(0, |entry| entry.used);
        let end = offset + data.len();
        head.and_then(|entry| {
            entry.used = end;
            match &mut entry.stored {
                Stored::Ram { block } => block.bytes_mut(),
                Stored::Writing { .. } | Stored::Disk { .. } => None,
            }
        })
        .and_then(|block| block.get_mut(offset..end))
        .expect("an open head block is in RAM, owned by the arena alone and has room")
        .copy_from_slice(data);
        offset
    }

    /// Frees every block whose packets are all older than `pts`; how many packets that were.
    pub(crate) fn release_before(&mut self, pts: Timestamp) -> u64 {
        self.release_while(|entry| entry.index.is_before(pts))
    }

    /// Frees every block; how many packets they held.
    pub(crate) fn release_all(&mut self) -> u64 {
        self.release_while(|_| true)
    }

    fn release_while(&mut self, leaves: impl Fn(&Entry) -> bool) -> u64 {
        let mut packets = 0;
        while let Some(entry) = self.entries.pop_front_if(|entry| leaves(entry)) {
            packets += entry.index.run().len;
            self.payload -= entry.index.payload();
            if matches!(entry.stored, Stored::Ram { .. }) {
                self.forget_waiting(entry.seq);
            }
            self.release(entry);
        }
        if self.entries.is_empty() {
            self.head_closed = false;
        }
        self.trim_records();
        packets
    }

    /// The blocks that hold the packets with pts in `from..=to`, from the first of any stream to
    /// the last, as a snapshot shares them; closes the head when it is among them, so the shared
    /// bytes are never written again. A ring that `is_parked` takes no more RAM and leaves the
    /// running one its half (`crate::spill`, Several rings), so what it shares costs nobody room.
    pub(crate) fn share(
        &mut self,
        (from, to): (Timestamp, Timestamp),
        is_parked: bool,
    ) -> Result<Window, CutGap> {
        self.take_completions();
        let (mut first, mut last, mut end) = (usize::MAX, 0, NEVER);
        for stream in 0..STREAMS {
            let Some((block, pts)) = self.newest_by(stream, to).filter(|(_, pts)| *pts >= from)
            else {
                continue;
            };
            first = first.min(self.first_reaching(stream, from));
            last = last.max(block);
            end = end.max(pts);
        }
        if first > last {
            return Err(CutGap::Nothing);
        }
        if !is_parked && !self.admits(first, last) {
            self.counts.cuts_refused += 1;
            return Err(CutGap::NoRam);
        }
        let readers = self.spill.as_ref().map(|spill| &spill.access().readers);
        let share = |entry: &Entry| {
            let bytes = match &entry.stored {
                Stored::Ram { block } | Stored::Writing { block, .. } => Shared::Ram(block.clone()),
                Stored::Disk { slot } => {
                    if let Some(readers) = readers {
                        readers.hold(*slot);
                    }
                    Shared::Disk { slot: *slot, used: entry.used }
                }
            };
            SharedBlock { bytes, run: entry.index.run() }
        };
        let blocks: Vec<_> = self.entries.range(first..=last).map(share).collect();
        if last + 1 == self.entries.len() {
            self.head_closed = true;
        }
        let run =
            |at: Option<&SharedBlock>| at.map_or(0..0, |b| b.run.first..b.run.first + b.run.len);
        let records = self.records.share(run(blocks.first()).start, run(blocks.last()).end);
        Ok(Window { blocks, records, end })
    }

    /// The first block that holds a packet of `stream` at or after `pts`; past the last block
    /// without one.
    fn first_reaching(&self, stream: usize, pts: Timestamp) -> usize {
        self.entries.partition_point(|entry| entry.index.newest_of(stream) < pts)
    }

    /// The newest packet of `stream` at or before `to`: its block and its pts.
    fn newest_by(&self, stream: usize, to: Timestamp) -> Option<(usize, Timestamp)> {
        let past = self.entries.partition_point(|entry| entry.index.newest_of(stream) <= to);
        // The first block that goes past `to` may begin before it.
        if let Some(entry) = self.entries.get(past)
            && entry.index.first_of(stream).is_some_and(|first| first <= to)
        {
            let of_stream =
                |(pts, record): &(Timestamp, &Record)| record.kind.stream() == stream && *pts <= to;
            let (pts, _) = self.records.chunks().of(entry.index.run()).rev().find(of_stream)?;
            return Some((past, pts));
        }
        let pts = self.entries.get(past.checked_sub(1)?)?.index.newest_of(stream);
        // Blocks without the stream carry its newest pts on: the packet is in the first of them.
        Some((self.first_reaching(stream, pts), pts))
    }

    /// The newest pts of `stream` before `pts`, in a block still in the ring.
    pub(crate) fn newest_before(&self, stream: usize, pts: Timestamp) -> Option<Timestamp> {
        let (_, newest) = self.newest_by(stream, pts - TimeSpan::from_hns(1))?;
        (newest != NEVER).then_some(newest)
    }

    fn head_takes(&self, pts: Timestamp, len: usize) -> bool {
        !self.head_closed
            && self.entries.back().is_some_and(|head| {
                head.used + len <= self.block_size && head.index.delta(pts).is_some()
            })
    }

    /// The index of the next block, whose first packet will be at `base`.
    fn next_index(&self, base: Timestamp) -> Index {
        let newest = self.entries.back().map_or([NEVER; STREAMS], |head| head.index.newest());
        Index::new(base, newest, self.records.next())
    }

    fn open_block(&mut self, base: Timestamp) {
        self.close_head();
        let index = self.next_index(base);
        let block = if let Some(block) = self.pool.pop() {
            self.pooled -= block.heap();
            block
        } else {
            self.counts.blocks_allocated += 1;
            Block::new(self.block_size, self.align, &self.total)
        };
        self.ram += block.heap();
        let size = byte_len(self.block_size);
        self.in_use += size;
        self.push_entry(Stored::Ram { block }, index, (0, size));
        self.head_closed = false;
    }

    /// A block of exactly `data`, already in it; at the RAM limit it takes the place of pooled
    /// ones.
    fn open_jumbo(&mut self, base: Timestamp, data: &[u8]) {
        self.close_head();
        while self.limit.is_some_and(|limit| self.total.bytes() + byte_len(data.len()) > limit)
            && let Some(pooled) = self.pool.pop()
        {
            self.pooled -= pooled.heap();
        }
        let index = self.next_index(base);
        let block = Block::of(data, &self.total);
        self.counts.blocks_allocated += 1;
        self.counts.jumbo_blocks += 1;
        let size = byte_len(data.len());
        self.ram += block.heap();
        self.in_use += size;
        self.push_entry(Stored::Ram { block }, index, (data.len(), size));
        self.head_closed = true;
    }

    fn push_entry(&mut self, stored: Stored, index: Index, (used, size): (usize, u64)) {
        self.entries.push_back(Entry { seq: self.next_seq, stored, index, used, size });
        self.next_seq += 1;
    }

    /// The head stops taking packets: in SSD mode it waits for the drive, behind those that wait
    /// already, and the oldest of them are handed over.
    fn close_head(&mut self) {
        let block_size = byte_len(self.block_size);
        let Some(head) = self.entries.back() else { return };
        // A jumbo block fits no slot.
        if self.spill.is_none() || head.size != block_size {
            return;
        }
        let seq = head.seq;
        self.waiting.push_back(seq);
        self.hand_over(HAND_OVERS);
        if self.waiting.back() == Some(&seq) {
            self.counts.blocks_kept_in_ram += 1;
        }
    }

    /// Hands up to `most` waiting blocks to the spill thread, oldest first.
    fn hand_over(&mut self, most: usize) {
        let mut handed = 0;
        while handed < most
            && let Some(&seq) = self.waiting.front()
        {
            let index = self.index_of(seq);
            let entry = index.and_then(|index| self.entries.get_mut(index));
            let (Some(spill), Some(Entry { stored, used, .. })) = (self.spill.as_mut(), entry)
            else {
                return;
            };
            let Stored::Ram { block } = stored else { return };
            match spill.queue(seq, block, *used) {
                Ok(slot) => *stored = Stored::Writing { block: block.clone(), slot },
                Err(reason) => {
                    if matches!(reason, NotQueued::NoSlot) {
                        self.counts.slots_exhausted += 1;
                    }
                    return;
                }
            }
            self.waiting.pop_front();
            handed += 1;
        }
    }

    /// Takes every finished write; each block that left RAM makes room for one that waits.
    pub(crate) fn take_completions(&mut self) {
        while let Some(done) = self.spill.as_mut().and_then(Spill::completion) {
            let written = done.written;
            self.complete(done);
            if written {
                self.hand_over(1);
            }
        }
    }

    fn complete(&mut self, done: SpillDone) {
        let SpillDone { seq, slot, block, written, took } = done;
        let counts = &mut self.counts;
        counts.spill_write_total = counts.spill_write_total + took;
        counts.spill_write_max = counts.spill_write_max.max(took);
        if written {
            counts.blocks_spilled += 1;
        } else {
            counts.spill_failures += 1;
        }
        let index = self.index_of(seq);
        let entry = index.and_then(|i| self.entries.get_mut(i)).filter(|entry| {
            matches!(entry.stored, Stored::Writing { slot: writing, .. } if writing == slot)
        });
        match entry {
            Some(entry) if written => {
                // Drops the ring's reference first, so the pool sees the block unshared.
                entry.stored = Stored::Disk { slot };
                self.ram = self.ram.saturating_sub(block.heap());
                self.recycle(block);
            }
            Some(entry) => {
                // The write failed: the block waits for another slot, behind the others, for
                // the next block that closes (`crate::spill`, The limit).
                entry.stored = Stored::Ram { block };
                self.waiting.push_back(seq);
                self.counts.blocks_kept_in_ram += 1;
                if let Some(spill) = self.spill.as_mut() {
                    spill.put_aside(slot);
                }
            }
            None => {
                // The ring evicted it while it was written: nobody reads the slot, and its RAM,
                // counted until now, comes back.
                if let Some(spill) = self.spill.as_mut() {
                    spill.give_back(slot);
                }
                self.ram = self.ram.saturating_sub(block.heap());
                self.recycle(block);
            }
        }
    }

    fn release(&mut self, entry: Entry) {
        self.in_use = self.in_use.saturating_sub(entry.size);
        match entry.stored {
            Stored::Ram { block } => {
                self.ram = self.ram.saturating_sub(block.heap());
                self.recycle(block);
            }
            // The spill thread still holds a block under its write, so its RAM stays counted; its
            // completion pools it and frees the slot.
            Stored::Writing { .. } => {}
            Stored::Disk { slot } => {
                if let Some(spill) = self.spill.as_mut() {
                    spill.release(slot);
                }
            }
        }
    }

    fn recycle(&mut self, mut block: Block) {
        if block.is_shared() {
            // A snapshot still reads it; its last reference frees the block.
            self.counts.blocks_held += 1;
            return;
        }
        let standard = block.len() == self.block_size;
        let fits = self.ram + self.pooled + block.heap() <= self.keep_limit;
        // A drive that caught up leaves more in RAM for a while: one spare is kept even then.
        let spare = self.limit.is_some() && self.pool.is_empty();
        if standard && (fits || spare) {
            self.pooled += block.heap();
            self.pool.push(block);
        }
    }
}
