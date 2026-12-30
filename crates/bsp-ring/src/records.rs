//! The records of the ring's packets: what each one is, when it is and where it starts in its
//! block, 16 bytes apiece in the order the packets came, whatever their stream.
//!
//! - **Chunks.** They lie in chunks of [`CHUNK`] records one behind the other, and a block names
//!   its own by a [`Run`]. A chunk never grows: whatever the bitrate, and so however many packets
//!   a block holds, a push writes one record into room that is there. A list a block, sized by
//!   the one before it, grew and moved its records under the ring's lock when the bitrate fell.
//! - **Bound.** The packets since the oldest one the ring holds, those given up among them
//!   (`crate::spill`, The limit) included, and up to two chunks. A chunk goes back once the ring
//!   begins after it, and waits for the next: as many are kept as the ring ever filled, so a push
//!   takes one from the allocator only while the ring reaches back over more packets than ever
//!   before.
//! - **Replacements.** A chunk that a snapshot still reads when the ring has passed it does not
//!   come back. So the cut brings one for each it shares, [`REPLACED`] at most, and they stay for
//!   the next cut.
//! - **RAM.** They stay in RAM when the bytes go to the drive (`crate::spill`), so a clip knows
//!   its window without reading one.
//! - **Shared** ([`Log::share`]). A snapshot takes a reference to each chunk its blocks reach
//!   into, and a copy of the one being filled, at most 16 KiB: only the ring writes into that.

use std::collections::VecDeque;
use std::sync::Arc;

use bsp_model::time::{TimeSpan, Timestamp};

use crate::block::byte_len;
use crate::snapshot::PacketKind;

/// The records of a chunk, 16 KiB: 3.6 s at 144 fps with three tracks. Our own number.
const CHUNK: u64 = 1024;
const CHUNK_LEN: usize = 1024;

/// The chunks a cut brings at most (module doc, Replacements), 512 KiB: the ring passes that many
/// in 1.5 min, in which a drive writes the 24 GB of a clip of 75 min. Our own number.
const REPLACED: usize = 32;

/// One packet of a block. Its pts counts from the block's base, which 32 bits hold for 214
/// seconds either way: a packet further away starts the next block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record {
    /// Hundreds of nanoseconds since the block's base; negative for a packet that came after one
    /// of another stream with a later pts.
    pub(crate) delta: i32,
    /// Where its bytes start in the block; blocks are at most 16 MiB, jumbo packets start at 0.
    pub(crate) offset: u32,
    pub(crate) len: u32,
    pub(crate) kind: PacketKind,
}

/// The records of one block, by their numbers in the ring's log.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Run {
    /// The pts of the first packet written into the block.
    pub(crate) base: Timestamp,
    pub(crate) first: u64,
    pub(crate) len: u64,
}

type Chunk = Arc<Vec<Record>>;

fn empty_chunk() -> Chunk {
    Arc::new(Vec::with_capacity(CHUNK_LEN))
}

/// Neighbouring chunks of the log.
#[derive(Clone, Debug, Default)]
pub(crate) struct Chunks {
    list: VecDeque<Chunk>,
    /// The number of the first of them, counted since the ring was made.
    front: u64,
}

impl Chunks {
    /// The record at `index` of `run`, with its pts.
    pub(crate) fn get(&self, run: &Run, index: u64) -> Option<(Timestamp, &Record)> {
        let number = run.first + (index < run.len).then_some(index)?;
        let chunk = usize::try_from((number / CHUNK).checked_sub(self.front)?).ok()?;
        let record = self.list.get(chunk)?.get(usize::try_from(number % CHUNK).ok()?)?;
        Some((run.base + TimeSpan::from_hns(i64::from(record.delta)), record))
    }

    pub(crate) fn of(
        &self,
        run: Run,
    ) -> impl DoubleEndedIterator<Item = (Timestamp, &Record)> + use<'_> {
        (0..run.len).filter_map(move |index| self.get(&run, index))
    }
}

/// The records of every packet in the ring (module doc).
#[derive(Debug, Default)]
pub(crate) struct Log {
    chunks: Chunks,
    /// The number of the next record.
    next: u64,
    /// Empty chunks for the next ones (module doc, Bound).
    spare: Vec<Chunk>,
}

impl Log {
    /// Makes room for the chunks of `packets`: no push grows the lists that hold them.
    pub(crate) fn reserve(&mut self, packets: u64) {
        let Ok(chunks) = usize::try_from(packets / CHUNK + 2) else { return };
        self.chunks.list.reserve(chunks.saturating_sub(self.chunks.list.len()));
        self.spare.reserve(chunks.saturating_sub(self.spare.len()));
    }

    /// The number of the next record.
    pub(crate) fn next(&self) -> u64 {
        self.next
    }

    pub(crate) fn chunks(&self) -> &Chunks {
        &self.chunks
    }

    pub(crate) fn push(&mut self, record: Record) {
        if self.next.is_multiple_of(CHUNK) {
            self.chunks.list.push_back(self.spare.pop().unwrap_or_else(empty_chunk));
        }
        let head = self.chunks.list.back_mut().and_then(Arc::get_mut);
        head.expect("the chunk being filled belongs to the ring alone").push(record);
        self.next += 1;
    }

    /// Forgets the records before number `first`, whole chunks at a time.
    pub(crate) fn release_before(&mut self, first: u64) {
        while (self.chunks.front + 1) * CHUNK <= first
            && let Some(mut chunk) = self.chunks.list.pop_front()
        {
            self.chunks.front += 1;
            // One a snapshot still reads is the snapshot's to free.
            if let Some(records) = Arc::get_mut(&mut chunk) {
                records.clear();
                self.spare.push(chunk);
            }
        }
    }

    /// The chunks that hold the records from number `first` up to `end`, for a snapshot (module
    /// doc, Shared and Replacements).
    pub(crate) fn share(&mut self, first: u64, end: u64) -> Chunks {
        let front = first / CHUNK;
        let skip = usize::try_from(front - self.chunks.front).unwrap_or(usize::MAX);
        let filling = self.next / CHUNK;
        let numbered = (front..end.div_ceil(CHUNK)).zip(self.chunks.list.iter().skip(skip));
        let share = |(number, chunk): (u64, &Chunk)| {
            if number == filling { Arc::new(Vec::clone(chunk)) } else { Arc::clone(chunk) }
        };
        let list: VecDeque<_> = numbered.map(share).collect();
        let replaced = list.len().min(REPLACED);
        self.spare.extend((self.spare.len()..replaced).map(|_| empty_chunk()));
        Chunks { list, front }
    }
}

const _: () = assert!(size_of::<Record>() == 16 && byte_len(CHUNK_LEN) == CHUNK);
