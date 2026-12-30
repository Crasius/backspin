//! The byte arena under the ring: fixed-size, reference-counted blocks in write order, recycled
//! through a pool, and in SSD mode handed to the spill thread once closed (`crate::spill`).
//!
//! Packets are appended to the newest block (the head), and their records to its list
//! (`crate::block`). A packet never spans two blocks: one that does not fit the rest of the head,
//! or lies too far from its base in time, starts a fresh block, and one larger than a block gets
//! a block of exactly its size (a jumbo block, counted, never pooled). The ring frees a block
//! once every packet in it is older than the ring's oldest keyframe. Only the head is ever
//! written, and only while the arena owns it alone; sharing the head closes it.
//!
//! - **Where a block lives** ([`Stored`]). In memory mode every block stays in RAM. In SSD mode
//!   the head is in RAM; when the next block opens, the closed one goes to the spill thread
//!   (`Writing`: still readable in RAM), and once its write is done it lives only in its slot
//!   (`Disk`) and its RAM goes back to the pool. A jumbo block stays in RAM, and so does a block
//!   that waits for the disk (`crate::spill`, The limit); one given up there keeps its place in
//!   the order, without bytes or packets (`GivenUp`).
//! - **Budget and RAM.** The budget counts every block in use, wherever it lives (`in_use`); the
//!   RAM the arena holds is the blocks in RAM or being written (`ram`, a block the ring evicted
//!   while it was written included until its write is done) plus the pool.
//! - **Pool.** A freed block is pooled while RAM plus pool stays within the keep limit: the budget
//!   plus one block in memory mode, [`SSD_RAM_BLOCKS`] blocks in SSD mode. So after the first fill
//!   a push takes a pooled block instead of allocating (RS-ENG-02). A block that a
//!   [`crate::Snapshot`] still shares when it is freed is not pooled: the ring drops its
//!   reference, the snapshot frees it, and the arena allocates a replacement when it next needs
//!   one (`blocks_held` counts these).
//!   A block's record list is recycled the same way: up to [`SPARE_LISTS`] empty ones wait for
//!   the next blocks. While a ring fills for the first time every block gets a list of its own,
//!   sized by the one before it, so a push makes one short allocation a block and never moves
//!   more than one block's records.
//! - **Alignment.** In SSD mode a block's window starts on [`SPILL_ALIGN`] bytes of its buffer
//!   (`crate::spill`, Alignment), which costs at most that much per block.

use std::collections::VecDeque;

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use crate::block::{Block, Index, NEVER, Ram, Record, RecordList, Records, STREAMS, byte_len};
use crate::ring::CutGap;
use crate::snapshot::PacketKind;
use crate::spill::{
    DiskAccess, NotQueued, SPILL_ALIGN, SPILL_QUEUE, Spill, SpillDone, spill_slots,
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

/// The empty record lists kept for the next blocks (module doc, Pool): more than the blocks one
/// GOP frees at any rate the settings take. Our own number.
const SPARE_LISTS: usize = 32;

/// Where a block in use keeps its bytes (module doc, Where a block lives).
enum Stored {
    /// In RAM: the head, a block of a jumbo packet, or in SSD mode a closed one that waits for
    /// the drive.
    Ram { block: Block },
    /// Handed to the spill thread for `slot`; the ring keeps a reference until the write is done.
    Writing { block: Block, slot: u32 },
    /// In `slot` of the ring file only.
    Disk { slot: u32 },
    /// Given up at the RAM limit (`crate::spill`, The limit): no bytes, no packets.
    GivenUp,
}

struct Entry {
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
    pub(crate) records: Records,
}

/// The bytes of a shared block.
pub(crate) enum Shared {
    Ram(Block),
    /// Read from `slot` of the ring file; `used` bytes hold packets.
    Disk {
        slot: u32,
        used: usize,
    },
    /// Given up between two blocks of the window: it holds none of its packets.
    GivenUp,
}

/// The blocks that hold a window of the ring, as a snapshot shares them.
pub(crate) struct Window {
    pub(crate) blocks: Vec<SharedBlock>,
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
    /// Blocks in use, oldest first; the front block has sequence number `front_seq`.
    entries: VecDeque<Entry>,
    front_seq: u64,
    /// The head takes no more packets: a snapshot shares it or it is a jumbo block.
    head_closed: bool,
    pool: Vec<Block>,
    /// Empty record lists, at most [`SPARE_LISTS`].
    lists: Vec<RecordList>,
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
    /// The closed blocks the drive has not taken, oldest first, by their sequence numbers; a
    /// block that left the ring meanwhile is passed over. At most the RAM limit's blocks.
    waiting: VecDeque<u64>,
    /// Every block in RAM, whoever holds it.
    total: Ram,
    /// The most RAM all of them may hold; `None` in memory mode, whose budget bounds it.
    limit: Option<u64>,
    pub(crate) counts: Counts,
}

impl Arena {
    /// Memory mode without `spill`, SSD mode with it and the RAM it may take.
    pub(crate) fn new(block_size: usize, budget: u64, spill: Option<(Spill, u64)>) -> Self {
        let block = byte_len(block_size).max(1);
        let slots = (budget / block).saturating_add(2).min(MAX_RESERVED_SLOTS);
        let slots = usize::try_from(slots).unwrap_or(0);
        let (spill, limit) =
            spill.map_or((None, None), |(spill, limit)| (Some(spill), Some(limit)));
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
            front_seq: 0,
            head_closed: false,
            pool: Vec::with_capacity(usize::try_from(pool).unwrap_or(0)),
            lists: Vec::with_capacity(SPARE_LISTS),
            payload: 0,
            in_use: 0,
            ram: 0,
            pooled: 0,
            keep_limit,
            spill,
            waiting: VecDeque::with_capacity(usize::try_from(pool).unwrap_or(0)),
            total: Ram::default(),
            limit,
            counts: Counts::default(),
        }
    }

    pub(crate) fn block_size(&self) -> usize {
        self.block_size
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

    /// Heap bytes of every block of the ring, whoever holds it.
    pub(crate) fn total(&self) -> u64 {
        self.total.bytes()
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

    /// Whether a packet of `len` bytes at `pts` needs a block the RAM limit has no room for.
    pub(crate) fn lacks_ram(&self, pts: Timestamp, len: usize) -> bool {
        let Some(limit) = self.limit else { return false };
        let is_jumbo = len > self.block_size;
        if !is_jumbo && (self.head_takes(pts, len) || !self.pool.is_empty()) {
            return false;
        }
        let block = if is_jumbo { len } else { self.block_size + self.align - 1 };
        self.total.bytes() + byte_len(block) > limit
    }

    /// Gives up the oldest block in RAM that is neither the head, nor under a write, nor shared
    /// with a snapshot, and with it every such block after it whose packets are all older than
    /// the first keyframe after it, which `next_key` finds: they are of no use without it. `None`
    /// when there is no such block.
    pub(crate) fn give_up(
        &mut self,
        next_key: impl Fn(Timestamp) -> Option<Timestamp>,
    ) -> Option<Lost> {
        let head = self.entries.len().checked_sub(1)?;
        let first = (0..head).find(|&index| self.may_give_up(index).is_some())?;
        let mut lost = self.drop_block(first)?;
        let key = next_key(lost.to);
        for index in first + 1..head {
            let depends = self
                .entries
                .get(index)
                .is_some_and(|entry| key.is_none_or(|key| entry.index.is_before(key)));
            if !depends {
                break;
            }
            if self.may_give_up(index).is_some()
                && let Some(more) = self.drop_block(index)
            {
                lost.from = lost.from.min(more.from);
                lost.to = lost.to.max(more.to);
            }
        }
        Some(lost)
    }

    /// The RAM that giving up the block at `index` frees; `None` when nobody may: a snapshot
    /// reads it, the drive writes it, or its bytes are gone from RAM.
    fn may_give_up(&mut self, index: usize) -> Option<u64> {
        match &mut self.entries.get_mut(index)?.stored {
            Stored::Ram { block } => (!block.is_shared()).then(|| block.heap()),
            Stored::Writing { .. } | Stored::Disk { .. } | Stored::GivenUp => None,
        }
    }

    /// Drops the bytes and the packets of the block at `index`, which stays as an empty place
    /// in the order; its RAM goes to the pool, for the packet that needs it.
    fn drop_block(&mut self, index: usize) -> Option<Lost> {
        let entry = self.entries.get_mut(index)?;
        let (from, to) = entry.index.span()?;
        let Stored::Ram { block } = std::mem::replace(&mut entry.stored, Stored::GivenUp) else {
            return None;
        };
        self.payload -= entry.index.payload();
        self.counts.packets_given_up += entry.index.forget();
        self.counts.blocks_given_up += 1;
        self.in_use = self.in_use.saturating_sub(std::mem::take(&mut entry.size));
        self.ram = self.ram.saturating_sub(block.heap());
        if block.len() == self.block_size {
            self.pooled += block.heap();
            self.pool.push(block);
        }
        Some(Lost { from, to })
    }

    /// Whether a snapshot of the blocks `first..=last` leaves the ring enough RAM to go on at the
    /// limit: what no give-up can free (the blocks snapshots share, those under a write, these)
    /// and the rest of the [`LIVE_BLOCKS`] stay within it.
    fn admits(&mut self, first: usize, last: usize) -> bool {
        let (Some(limit), Some(spill)) = (self.limit, self.spill.as_ref()) else { return true };
        let block = byte_len(self.block_size + self.align - 1);
        // While the drive keeps up, RAM holds a few blocks and no look at them is needed.
        if self.total.bytes() + LIVE_BLOCKS * block <= limit {
            return true;
        }
        // The head and the blocks under a write are live ones, unless this snapshot shares them.
        let shared = self.entries.range(first..=last);
        let writing = shared.filter(|entry| matches!(entry.stored, Stored::Writing { .. })).count();
        let head = u64::from(last + 1 < self.entries.len());
        let live = head + spill.in_flight().saturating_sub(byte_len(writing));
        let others = (0..first).chain(last + 1..self.entries.len());
        let free: u64 = others.filter_map(|index| self.may_give_up(index)).sum();
        let kept = self.total.bytes().saturating_sub(self.pooled + free);
        kept + LIVE_BLOCKS.saturating_sub(live) * block <= limit
    }

    fn index_of(&self, seq: u64) -> Option<usize> {
        let index = usize::try_from(seq.checked_sub(self.front_seq)?).ok()?;
        (index < self.entries.len()).then_some(index)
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
        head.index.push(kind, pts, offset, len);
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
                Stored::Writing { .. } | Stored::Disk { .. } | Stored::GivenUp => None,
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
            self.front_seq += 1;
            packets += byte_len(entry.index.records().len());
            self.payload -= entry.index.payload();
            self.release(entry);
        }
        if self.entries.is_empty() {
            self.head_closed = false;
        }
        packets
    }

    /// The blocks that hold the packets with pts in `from..=to`, from the first of any stream to
    /// the last, as a snapshot shares them; closes the head when it is among them, so the shared
    /// bytes are never written again.
    pub(crate) fn share(&mut self, from: Timestamp, to: Timestamp) -> Result<Window, CutGap> {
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
        if !self.admits(first, last) {
            self.counts.cuts_refused += 1;
            return Err(CutGap::NoRam);
        }
        let readers = self.spill.as_ref().map(|spill| &spill.access().readers);
        let share = |entry: &Entry| {
            let bytes = match &entry.stored {
                Stored::Ram { block } | Stored::Writing { block, .. } => Shared::Ram(block.clone()),
                Stored::GivenUp => Shared::GivenUp,
                Stored::Disk { slot } => {
                    if let Some(readers) = readers {
                        readers.hold(*slot);
                    }
                    Shared::Disk { slot: *slot, used: entry.used }
                }
            };
            SharedBlock { bytes, records: entry.index.records().clone() }
        };
        let blocks = self.entries.range(first..=last).map(share).collect();
        if last + 1 == self.entries.len() {
            self.head_closed = true;
        }
        Ok(Window { blocks, end })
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
            let (pts, _) = entry.index.records().iter().rev().find(of_stream)?;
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
            && self
                .entries
                .back()
                .is_some_and(|head| head.used + len <= self.block_size && head.index.reaches(pts))
    }

    /// The index of the next block, whose first packet will be at `base`.
    fn next_index(&mut self, base: Timestamp) -> Index {
        let head = self.entries.back().map(|head| &head.index);
        let newest = head.map_or([NEVER; STREAMS], Index::newest);
        let packets = head.map_or(0, |index| index.records().len());
        let list = self.lists.pop().unwrap_or_else(|| RecordList::sized_like(packets));
        Index::new(base, newest, list)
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
        self.entries.push_back(Entry { stored: Stored::Ram { block }, index, used: 0, size });
        self.head_closed = false;
    }

    /// A block of exactly `data`, already in it.
    fn open_jumbo(&mut self, base: Timestamp, data: &[u8]) {
        self.close_head();
        let index = self.next_index(base);
        let block = Block::of(data, &self.total);
        self.counts.blocks_allocated += 1;
        self.counts.jumbo_blocks += 1;
        let size = byte_len(data.len());
        self.ram += block.heap();
        self.in_use += size;
        let stored = Stored::Ram { block };
        self.entries.push_back(Entry { stored, index, used: data.len(), size });
        self.head_closed = true;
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
        let seq = self.front_seq + byte_len(self.entries.len() - 1);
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
            let (Some(spill), Some(entry)) = (self.spill.as_mut(), entry) else {
                // The ring evicted it.
                self.waiting.pop_front();
                continue;
            };
            if let Stored::Ram { block } = &entry.stored {
                match spill.queue(seq, block, entry.used) {
                    Ok(slot) => entry.stored = Stored::Writing { block: block.clone(), slot },
                    Err(reason) => {
                        if matches!(reason, NotQueued::NoSlot) {
                            self.counts.slots_exhausted += 1;
                        }
                        return;
                    }
                }
                handed += 1;
            }
            self.waiting.pop_front();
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
        let index = seq.checked_sub(self.front_seq).and_then(|i| usize::try_from(i).ok());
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
        if self.lists.len() < SPARE_LISTS
            && let Some(list) = entry.index.into_list()
        {
            self.lists.push(list);
        }
        match entry.stored {
            Stored::Ram { block } => {
                self.ram = self.ram.saturating_sub(block.heap());
                self.recycle(block);
            }
            // The spill thread still holds a block under its write, so its RAM stays counted; its
            // completion pools it and frees the slot. One given up holds nothing.
            Stored::Writing { .. } | Stored::GivenUp => {}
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
        if standard && self.ram + self.pooled + block.heap() <= self.keep_limit {
            self.pooled += block.heap();
            self.pool.push(block);
        }
    }
}
