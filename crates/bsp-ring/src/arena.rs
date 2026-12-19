//! The byte arena under the ring: fixed-size, reference-counted blocks in write order, recycled
//! through a pool, and in SSD mode handed to the spill thread once closed (`crate::spill`).
//!
//! Packets are appended to the newest block (the head). A packet never spans two blocks: one that
//! does not fit the rest of the head starts a fresh block, and one larger than a block gets a
//! block of exactly its size (a jumbo block, counted, never pooled). Blocks carry a sequence
//! number; a packet's [`Location`] is its block's number and its offset there, so the ring frees
//! blocks by number once no packet in them is alive. Only the head is ever written, and only
//! while the arena owns it alone; sharing the head closes it.
//!
//! - **Where a block lives** ([`Stored`]). In memory mode every block stays in RAM. In SSD mode
//!   the head is in RAM; when the next block opens, the closed one goes to the spill thread
//!   (`Writing`: still readable in RAM), and once its write is done it lives only in its slot
//!   (`Disk`) and its RAM goes back to the pool. A jumbo block stays in RAM, and so does a block
//!   the disk could not take (`crate::spill`, Overflow).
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
use std::sync::Arc;

use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use crate::spill::{
    DiskAccess, NotQueued, SPILL_ALIGN, SPILL_QUEUE, Spill, SpillDone, spill_slots,
};

/// Where a packet's bytes start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Location {
    /// The block's sequence number.
    pub(crate) seq: u64,
    /// The offset inside the block; blocks are at most 16 MiB, jumbo packets start at 0.
    pub(crate) offset: u32,
}

/// Upper bound of block slots reserved up front: 1 TiB of 16 MiB blocks. A larger budget still
/// works; its slot vectors then grow during the first fill.
const MAX_RESERVED_SLOTS: u64 = 65_536;
/// The RAM blocks SSD mode keeps at most (module doc, Pool): the head, a full spill queue, the
/// block under the spill thread's write and one spare.
const SSD_RAM_BLOCKS: u64 = SPILL_QUEUE as u64 + 3;

/// A block's bytes in RAM: a window of `len` bytes from `start` of its buffer (module doc,
/// Alignment).
#[derive(Clone)]
pub(crate) struct Block {
    /// A boxed slice inside the `Arc`, not an `Arc<[u8]>`: see [`Block::new`].
    buf: Arc<Box<[u8]>>,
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
    /// load; this way it takes 10 µs in both (`arena_tests`,
    /// `block_allocation_measure`).
    fn new(len: usize, align: usize) -> Self {
        let buf = Arc::new(vec![0_u8; len + align - 1].into_boxed_slice());
        // A byte buffer always has an aligned offset; were there none, the unbuffered write of
        // this block fails and it stays in RAM (counted).
        let start = buf.as_ptr().align_offset(align);
        let start = if start < align { start } else { 0 };
        Self { buf, start, len }
    }

    fn of(data: &[u8]) -> Self {
        Self { buf: Arc::new(Box::from(data)), start: 0, len: data.len() }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.buf.get(self.start..self.start + self.len).unwrap_or_default()
    }

    /// The window, while nothing else shares the block.
    fn bytes_mut(&mut self) -> Option<&mut [u8]> {
        let window = self.start..self.start + self.len;
        Arc::get_mut(&mut self.buf)?.get_mut(window)
    }

    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    /// The heap bytes it holds, its alignment padding included.
    pub(crate) fn heap(&self) -> u64 {
        byte_len(self.buf.len())
    }

    fn is_shared(&mut self) -> bool {
        Arc::get_mut(&mut self.buf).is_none()
    }
}

/// Where a block in use keeps its bytes (module doc, Where a block lives).
enum Stored {
    /// In RAM. `waiting`: closed, but the disk could not take it yet, so the spill tries again.
    Ram { block: Block, waiting: bool },
    /// Handed to the spill thread for `slot`; the ring keeps a reference until the write is done.
    Writing { block: Block, slot: u32 },
    /// In `slot` of the ring file only.
    Disk { slot: u32 },
}

struct Entry {
    stored: Stored,
    /// Bytes written into it.
    used: usize,
    /// What it counts against the budget: the block size, or a jumbo block's length.
    size: u64,
}

/// A block as a snapshot shares it.
pub(crate) enum Shared {
    Ram(Block),
    /// Read from `slot` of the ring file; `used` bytes hold packets.
    Disk {
        slot: u32,
        used: usize,
    },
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
    /// Budget bytes of the blocks in use, wherever they live.
    in_use: u64,
    /// Heap bytes of the blocks in use that are in RAM (stored or being written).
    ram: u64,
    pooled: u64,
    /// The pool keeps a freed block only while RAM plus pool stays within this (module doc).
    keep_limit: u64,
    spill: Option<Spill>,
    /// RAM blocks marked `waiting`.
    waiting: usize,
    pub(crate) counts: Counts,
}

impl Arena {
    /// Memory mode without `spill`, SSD mode with it.
    pub(crate) fn new(block_size: usize, budget: u64, spill: Option<Spill>) -> Self {
        let block = byte_len(block_size).max(1);
        let slots = (budget / block).saturating_add(2).min(MAX_RESERVED_SLOTS);
        let slots = usize::try_from(slots).unwrap_or(0);
        let (align, keep_limit, pool) = if spill.is_some() {
            let heap = block + byte_len(SPILL_ALIGN - 1);
            (SPILL_ALIGN, heap.saturating_mul(SSD_RAM_BLOCKS), SSD_RAM_BLOCKS)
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
            in_use: 0,
            ram: 0,
            pooled: 0,
            keep_limit,
            spill,
            waiting: 0,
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

    /// What snapshots need to read disk blocks; `None` in memory mode.
    pub(crate) fn disk_access(&self) -> Option<DiskAccess> {
        self.spill.as_ref().map(|spill| spill.access().clone())
    }

    /// Copies `data` into the arena and returns where it starts. Takes the spill thread's
    /// finished writes first.
    pub(crate) fn write(&mut self, data: &[u8]) -> Location {
        self.take_completions();
        if data.len() > self.block_size {
            return self.write_jumbo(data);
        }
        if !self.head_has_room(data.len()) {
            self.open_block();
        }
        let seq = self.end_seq() - 1;
        let head = self.entries.back_mut();
        let offset = head.as_ref().map_or(0, |entry| entry.used);
        let end = offset + data.len();
        let dest = head
            .and_then(|entry| {
                entry.used = end;
                match &mut entry.stored {
                    Stored::Ram { block, .. } => block.bytes_mut(),
                    Stored::Writing { .. } | Stored::Disk { .. } => None,
                }
            })
            .and_then(|block| block.get_mut(offset..end))
            .expect("an open head block is in RAM, owned by the arena alone and has room");
        dest.copy_from_slice(data);
        let offset = u32::try_from(offset).expect("offsets stay below the block size of 16 MiB");
        Location { seq, offset }
    }

    /// Frees every block whose sequence number is below `seq`.
    pub(crate) fn release_before(&mut self, seq: u64) {
        while self.front_seq < seq {
            let Some(entry) = self.entries.pop_front() else { break };
            self.front_seq += 1;
            self.release(entry);
        }
        if self.entries.is_empty() {
            self.head_closed = false;
        }
    }

    pub(crate) fn release_all(&mut self) {
        self.release_before(self.end_seq());
    }

    /// The blocks `first..=last` as a snapshot shares them; closes the head when it is among
    /// them, so the shared bytes are never written again. `None` when the range is not in use.
    pub(crate) fn share(&mut self, first: u64, last: u64) -> Option<Vec<Shared>> {
        self.take_completions();
        let from = usize::try_from(first.checked_sub(self.front_seq)?).ok()?;
        let to = usize::try_from(last.checked_sub(self.front_seq)?).ok()?;
        if from > to || to >= self.entries.len() {
            return None;
        }
        let readers = self.spill.as_ref().map(|spill| &spill.access().readers);
        let shared = self
            .entries
            .range(from..=to)
            .map(|entry| match &entry.stored {
                Stored::Ram { block, .. } | Stored::Writing { block, .. } => {
                    Shared::Ram(block.clone())
                }
                Stored::Disk { slot } => {
                    if let Some(readers) = readers {
                        readers.hold(*slot);
                    }
                    Shared::Disk { slot: *slot, used: entry.used }
                }
            })
            .collect();
        if last + 1 == self.end_seq() {
            self.head_closed = true;
        }
        Some(shared)
    }

    /// One past the newest block's sequence number.
    fn end_seq(&self) -> u64 {
        self.front_seq + u64::try_from(self.entries.len()).unwrap_or(u64::MAX)
    }

    fn head_has_room(&self, len: usize) -> bool {
        !self.head_closed && self.entries.back().is_some_and(|e| e.used + len <= self.block_size)
    }

    fn open_block(&mut self) {
        self.close_head();
        let block = if let Some(block) = self.pool.pop() {
            self.pooled -= block.heap();
            block
        } else {
            self.counts.blocks_allocated += 1;
            Block::new(self.block_size, self.align)
        };
        self.ram += block.heap();
        let size = byte_len(self.block_size);
        self.in_use += size;
        self.entries.push_back(Entry {
            stored: Stored::Ram { block, waiting: false },
            used: 0,
            size,
        });
        self.head_closed = false;
    }

    fn write_jumbo(&mut self, data: &[u8]) -> Location {
        self.close_head();
        let block = Block::of(data);
        self.counts.blocks_allocated += 1;
        self.counts.jumbo_blocks += 1;
        let size = byte_len(data.len());
        self.ram += block.heap();
        self.in_use += size;
        let stored = Stored::Ram { block, waiting: false };
        self.entries.push_back(Entry { stored, used: data.len(), size });
        self.head_closed = true;
        Location { seq: self.end_seq() - 1, offset: 0 }
    }

    /// The head stops taking packets: in SSD mode it goes to the spill thread.
    fn close_head(&mut self) {
        if let Some(head) = self.entries.len().checked_sub(1) {
            self.spill_entry(head);
        }
    }

    /// Hands entry `index` to the spill thread when it is a standard block in RAM, counting a
    /// block the disk cannot take yet; `true` when the spill took it.
    fn spill_entry(&mut self, index: usize) -> bool {
        let block_size = byte_len(self.block_size);
        let seq = self.front_seq + u64::try_from(index).unwrap_or(u64::MAX);
        let (Some(spill), Some(entry)) = (self.spill.as_mut(), self.entries.get_mut(index)) else {
            return false;
        };
        let Stored::Ram { block, waiting } = &mut entry.stored else { return false };
        if entry.size != block_size {
            return false;
        }
        match spill.queue(seq, block, entry.used) {
            Ok(slot) => {
                if *waiting {
                    self.waiting -= 1;
                }
                let block = block.clone();
                entry.stored = Stored::Writing { block, slot };
                true
            }
            Err(reason) => {
                if !*waiting {
                    *waiting = true;
                    self.waiting += 1;
                    self.counts.blocks_kept_in_ram += 1;
                    if matches!(reason, NotQueued::NoSlot) {
                        self.counts.slots_exhausted += 1;
                    }
                }
                false
            }
        }
    }

    /// Takes every finished write; once one came, hands waiting blocks over again.
    fn take_completions(&mut self) {
        let mut came = false;
        while let Some(done) = self.spill.as_ref().and_then(Spill::completion) {
            came = true;
            self.complete(done);
        }
        if came && self.waiting > 0 {
            self.retry_waiting();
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
                // The write failed: the block stays in RAM until the ring evicts it, and is not
                // handed over again (`crate::spill`, Overflow).
                entry.stored = Stored::Ram { block, waiting: false };
                self.counts.blocks_kept_in_ram += 1;
                if let Some(spill) = self.spill.as_mut() {
                    spill.give_back(slot);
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

    /// Hands the waiting blocks over, newest first, until the spill takes no more.
    fn retry_waiting(&mut self) {
        let head = self.entries.len().saturating_sub(1);
        for index in (0..head).rev() {
            if self.waiting == 0 {
                return;
            }
            let waiting = self
                .entries
                .get(index)
                .is_some_and(|entry| matches!(entry.stored, Stored::Ram { waiting: true, .. }));
            if waiting && !self.spill_entry(index) {
                return;
            }
        }
    }

    fn release(&mut self, entry: Entry) {
        self.in_use = self.in_use.saturating_sub(entry.size);
        match entry.stored {
            Stored::Ram { block, waiting } => {
                if waiting {
                    self.waiting -= 1;
                }
                self.ram = self.ram.saturating_sub(block.heap());
                self.recycle(block);
            }
            Stored::Writing { .. } => {
                // The spill thread still holds it, so its RAM stays counted; its completion
                // pools it and frees the slot.
            }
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

fn byte_len(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "arena_tests.rs"]
mod tests;
