//! SSD mode: the ring's closed blocks leave RAM for slots of one file, and RAM keeps only
//! the head, the blocks being written and a small pool.
//!
//! - **Slots.** The file is [`spill_slots`] slots of one block each: the budget's blocks, plus
//!   [`SPILL_QUEUE`] and two more for the blocks a snapshot still reads after the ring evicted
//!   them. A slot comes back when the ring evicted its block and no [`crate::Snapshot`] still reads
//!   it; each snapshot counts its holds per slot ([`SlotReaders`]), the ring keeps the free list.
//!   Free slots go out lowest first while the file is filled for the first time, so the writes
//!   advance its valid data front to back and the file system zeroes no gap before a write
//!   \[untested\]. A ring that takes a larger budget gets more slots ([`Spill::grow`]): they follow
//!   the ones it has, and go out after the free ones among those, lowest first again. The counts of
//!   their readers are added without moving the ones snapshots hold ([`SlotReaders`]).
//! - **The spill thread** ([`SpillWorker`]) writes each closed block to its slot, through the
//!   [`SlotStore`] the engine opens (an unbuffered file), and sends the block back with the
//!   result. The ring hands blocks over with `try_send` on a channel of [`SPILL_QUEUE`] jobs and
//!   takes the results with `try_recv` on its next push, so neither side waits and the ring's lock
//!   is never held over file I/O (PL-01). Both channels are preallocated arrays: after warm-up a
//!   push, a hand-over and a completion allocate nothing (RS-ENG-02).
//! - **The limit (RS-ENG-03).** A closed block the disk has not taken waits in RAM, counted: the
//!   queue is full (the disk is behind), no slot is free (snapshots hold them) or its write
//!   failed. The oldest goes first: each finished write makes room for one that waits, and each
//!   block that closes hands two over, so a drive that catches up empties the queue and one that
//!   fails gets one block back per block that closes, in another slot. All blocks of the ring in
//!   RAM, whoever holds them (the head, those that wait or are under a write, jumbo packets, the
//!   pool, and the ones only a snapshot still reads), stay within the limit the ring was made
//!   with. A packet that needs a block there is no room for costs the oldest block that waits,
//!   and with it what depends on it: every waiting block up to the next keyframe, in video and
//!   sound, so what is left plays without a gap inside it. The hole splits a stretch
//!   (`crate::ring`); [`crate::ReplayRing::given_up`] says how long the holes are, for the
//!   recorder's health, and a clip whose moment lies in one shows the way up to it, or is refused
//!   with that reason once the way has left the ring ([`crate::CutGap::GivenUp`]). What giving up
//!   wins is counted first: when it is too little for the packet, since snapshots read the rest
//!   or the disk writes it, the ring keeps what it has and the newest packets are lost up to a
//!   keyframe that finds room. So that a clip does not cause that, a snapshot is refused
//!   ([`crate::CutGap::NoRam`]) once it would leave less than the blocks SSD mode works with; the
//!   one being filled and those under a write are never counted as free.
//! - **Several rings** (a parked game's and the running one's) lie on one drive and stand still
//!   together, so they share one limit ([`RamLimit`]). It counts a block until its last holder
//!   drops it, so also what a spill thread that was left in a hanging write still holds. Only the
//!   running ring takes more; before one starts or goes on, the parked ones make way
//!   ([`crate::ReplayRing::make_way`]) until half of the limit is free or its own already
//!   ([`crate::ReplayRing::owned`]): of two programs in turn neither takes the other's half.
//! - **Alignment.** Unbuffered reads and writes need sector-aligned offsets, lengths and buffer
//!   addresses \[docs: File Buffering\]. Block windows start on [`SPILL_ALIGN`] bytes in RAM, the
//!   block size is a multiple of it, and a write covers the block's used bytes rounded up to it.

use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, OnceLock};

use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::ByteSize;

use crate::block::{Block, Ram};

/// The alignment of every block window, write and read in SSD mode: a multiple of 512- and
/// 4096-byte sectors, the two sizes Windows volumes use (module doc, Alignment).
pub const SPILL_ALIGN: usize = 4096;
/// Closed blocks that may wait for the spill thread before one stays in RAM (module doc). Our own
/// number: 1.3 s of 100 Mbit/s in 4 MiB blocks.
pub const SPILL_QUEUE: usize = 4;
/// Completions the spill thread may have sent before the ring takes them: every block that can be
/// in flight, so the thread never waits for the ring.
const DONE_QUEUE: usize = 2 * SPILL_QUEUE + 2;

/// Where closed blocks go in SSD mode: slots of one block each. Reads and writes come from the
/// spill thread and from clip writers at the same time.
pub trait SlotStore: Send + Sync {
    /// Writes `bytes` (a multiple of [`SPILL_ALIGN`], from an aligned address) to the start of
    /// `slot`.
    fn write(&self, slot: u32, bytes: &[u8]) -> io::Result<()>;
    /// Reads the first `buf.len()` bytes (a multiple of [`SPILL_ALIGN`]) of `slot` into `buf`
    /// (an aligned address).
    fn read(&self, slot: u32, buf: &mut [u8]) -> io::Result<()>;
}

/// The slots the ring file needs for a ring of `budget` in blocks of `block` (module doc, Slots);
/// each slot is `block` rounded up to [`SPILL_ALIGN`] bytes, as `ReplayRing::with_spill` rounds it.
pub fn spill_slots(budget: ByteSize, block: ByteSize) -> u32 {
    let blocks = budget.as_bytes().div_ceil(aligned_block(block).as_bytes());
    let extra = u64::try_from(SPILL_QUEUE).unwrap_or(u64::MAX).saturating_add(2);
    u32::try_from(blocks.saturating_add(extra)).unwrap_or(u32::MAX)
}

/// `block` rounded up to [`SPILL_ALIGN`], at least one alignment unit.
pub(crate) fn aligned_block(block: ByteSize) -> ByteSize {
    let align = u64::try_from(SPILL_ALIGN).unwrap_or(4096);
    ByteSize::from_bytes(block.as_bytes().max(1).next_multiple_of(align))
}

/// The RAM the rings on one drive may take together (module doc, Several rings). Every clone
/// counts the same blocks.
#[derive(Clone, Debug)]
pub struct RamLimit {
    pub(crate) ram: Ram,
    pub(crate) limit: u64,
}

impl RamLimit {
    pub fn new(limit: ByteSize) -> Self {
        Self { ram: Ram::default(), limit: limit.as_bytes() }
    }

    /// What the rings hold now: every block in RAM, the ones only snapshots still read included.
    pub fn held(&self) -> ByteSize {
        ByteSize::from_bytes(self.ram.bytes())
    }
}

/// One closed block for its slot.
pub(crate) struct SpillJob {
    seq: u64,
    slot: u32,
    block: Block,
    /// The used bytes rounded up to [`SPILL_ALIGN`].
    len: usize,
}

/// A finished write: the block back for the ring's pool, and whether it is on the disk now.
pub(crate) struct SpillDone {
    pub(crate) seq: u64,
    pub(crate) slot: u32,
    pub(crate) block: Block,
    pub(crate) written: bool,
    pub(crate) took: TimeSpan,
}

/// How many snapshots hold each slot (module doc, Slots). Shared by the ring and its snapshots,
/// so it grows by a link: the counts a snapshot may be reading never move, and no reader takes a
/// lock.
pub(crate) struct SlotReaders {
    counts: Box<[AtomicU32]>,
    /// The counts of the slots after `counts`, once the ring grew past them.
    more: OnceLock<Box<SlotReaders>>,
}

impl SlotReaders {
    fn new(slots: u32) -> Self {
        Self { counts: (0..slots).map(|_| AtomicU32::new(0)).collect(), more: OnceLock::new() }
    }

    /// Counts for the slots below `slots`; the ones it has stay where they are. Only the ring
    /// calls it. A link holds at least as many slots as the ones before it, so a ring that grows
    /// often still walks few links.
    fn grow(&self, slots: u32) {
        let have = u32::try_from(self.counts.len()).unwrap_or(u32::MAX);
        let missing = slots.saturating_sub(have);
        if missing > 0 {
            self.more.get_or_init(|| Box::new(Self::new(missing.max(have)))).grow(missing);
        }
    }

    pub(crate) fn hold(&self, slot: u32) {
        if let Some(count) = self.count(slot) {
            count.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// A snapshot is done with `slot`; Release so the ring's Acquire load sees its reads ended.
    pub(crate) fn release(&self, slot: u32) {
        if let Some(count) = self.count(slot) {
            count.fetch_sub(1, Ordering::Release);
        }
    }

    fn is_free(&self, slot: u32) -> bool {
        self.count(slot).is_none_or(|count| count.load(Ordering::Acquire) == 0)
    }

    fn count(&self, slot: u32) -> Option<&AtomicU32> {
        let index = usize::try_from(slot).ok()?;
        if let Some(count) = self.counts.get(index) {
            return Some(count);
        }
        let have = u32::try_from(self.counts.len()).ok()?;
        self.more.get()?.count(slot.checked_sub(have)?)
    }
}

/// What a snapshot needs to read its disk blocks and give their slots back.
#[derive(Clone)]
pub(crate) struct DiskAccess {
    pub(crate) store: Arc<dyn SlotStore>,
    pub(crate) readers: Arc<SlotReaders>,
    pub(crate) block_size: usize,
}

/// Why a closed block could not be handed to the spill thread.
pub(crate) enum NotQueued {
    /// No slot is free: snapshots hold the rest.
    NoSlot,
    /// The queue is full or the thread is gone: the disk is behind.
    Behind,
}

/// The ring's side of SSD mode: the channels and the free slots.
pub(crate) struct Spill {
    access: DiskAccess,
    jobs: SyncSender<SpillJob>,
    done: Receiver<SpillDone>,
    /// Every slot it may use is below this.
    slots: u32,
    /// Free slots, the next one last.
    free: Vec<u32>,
    /// Slots the ring evicted while a snapshot still read them.
    held: Vec<u32>,
}

impl Spill {
    pub(crate) fn access(&self) -> &DiskAccess {
        &self.access
    }

    /// The ring may use the slots below `slots` from now on (module doc, Slots); fewer than it
    /// has changes nothing. Both lists get their room here, so no later push grows them.
    pub(crate) fn grow(&mut self, slots: u32) {
        let have = self.slots;
        if slots <= have {
            return;
        }
        self.access.readers.grow(slots);
        let room = usize::try_from(slots).unwrap_or(usize::MAX);
        self.free.reserve(room.saturating_sub(self.free.len()));
        self.held.reserve(room.saturating_sub(self.held.len()));
        // Below the free slots the file already holds, the lowest new one on top of the others.
        self.free.splice(0..0, (have..slots).rev());
        self.slots = slots;
    }

    /// Hands the closed block `seq` to the spill thread; its used bytes are `used`.
    pub(crate) fn queue(&mut self, seq: u64, block: &Block, used: usize) -> Result<u32, NotQueued> {
        let slot = self.take_slot().ok_or(NotQueued::NoSlot)?;
        let len = used.next_multiple_of(SPILL_ALIGN).min(block.len());
        match self.jobs.try_send(SpillJob { seq, slot, block: block.clone(), len }) {
            Ok(()) => Ok(slot),
            Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => {
                drop(job);
                self.free.push(slot);
                Err(NotQueued::Behind)
            }
        }
    }

    /// The next finished write, if one came.
    pub(crate) fn completion(&mut self) -> Option<SpillDone> {
        self.done.try_recv().ok()
    }

    /// A slot whose write failed or whose block left the ring while it was written: nobody reads
    /// it, so it is free at once.
    pub(crate) fn give_back(&mut self, slot: u32) {
        self.free.push(slot);
    }

    /// A slot whose write failed: it goes out again only after every other free one.
    pub(crate) fn put_aside(&mut self, slot: u32) {
        self.held.push(slot);
    }

    /// The ring evicted the block in `slot`: free unless a snapshot still reads it.
    pub(crate) fn release(&mut self, slot: u32) {
        if self.access.readers.is_free(slot) {
            self.free.push(slot);
        } else {
            self.held.push(slot);
        }
    }

    fn take_slot(&mut self) -> Option<u32> {
        if self.free.is_empty() {
            let readers = &self.access.readers;
            let free = &mut self.free;
            // `retain` moves nothing out of its buffer: no allocation (RS-ENG-02).
            self.held.retain(|&slot| {
                let is_free = readers.is_free(slot);
                if is_free {
                    free.push(slot);
                }
                !is_free
            });
        }
        self.free.pop()
    }
}

/// The spill thread's side: run it on a thread of its own ([`SpillWorker::run`]), or step it by
/// hand in a test ([`SpillWorker::try_step`]).
pub struct SpillWorker {
    store: Arc<dyn SlotStore>,
    jobs: Receiver<SpillJob>,
    done: SyncSender<SpillDone>,
}

impl SpillWorker {
    /// Writes every job until the ring is gone; `failed` hears about each write that failed (the
    /// engine logs the first).
    pub fn run(self, clock: &dyn Clock, mut failed: impl FnMut(u32, &io::Error)) {
        while let Ok(job) = self.jobs.recv() {
            if !self.write(job, clock, &mut failed) {
                return;
            }
        }
    }

    /// Writes one waiting job, if there is one; `false` when none waited.
    pub fn try_step(&self, clock: &dyn Clock, mut failed: impl FnMut(u32, &io::Error)) -> bool {
        match self.jobs.try_recv() {
            Ok(job) => {
                self.write(job, clock, &mut failed);
                true
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => false,
        }
    }

    /// `false` once the ring is gone.
    fn write(
        &self,
        job: SpillJob,
        clock: &dyn Clock,
        failed: &mut impl FnMut(u32, &io::Error),
    ) -> bool {
        let SpillJob { seq, slot, block, len } = job;
        let start = clock.now();
        let result = block
            .bytes()
            .get(..len)
            .ok_or_else(|| io::Error::other("a spill job longer than its block"))
            .and_then(|bytes| self.store.write(slot, bytes));
        let took = clock.now().since(start);
        if let Err(error) = &result {
            failed(slot, error);
        }
        let done = SpillDone { seq, slot, block, written: result.is_ok(), took };
        self.done.send(done).is_ok()
    }
}

/// The ring's and the spill thread's halves over `store` with `slots` slots.
pub(crate) fn pair(
    store: Arc<dyn SlotStore>,
    slots: u32,
    block_size: usize,
) -> (Spill, SpillWorker) {
    let (jobs, job_receiver) = mpsc::sync_channel(SPILL_QUEUE);
    let (done_sender, done) = mpsc::sync_channel(DONE_QUEUE);
    let readers = Arc::new(SlotReaders::new(slots));
    let access = DiskAccess { store: Arc::clone(&store), readers, block_size };
    // The lowest slot goes out first (module doc, Slots).
    let free = (0..slots).rev().collect();
    let held = Vec::with_capacity(usize::try_from(slots).unwrap_or(0));
    let spill = Spill { access, jobs, done, slots, free, held };
    (spill, SpillWorker { store, jobs: job_receiver, done: done_sender })
}
