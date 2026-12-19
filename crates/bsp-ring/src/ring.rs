//! The ring itself: the packet index per stream, eviction by whole GOPs, stretches, statistics
//! and snapshots. The design and the overflow policy are in the crate doc.
//!
//! **The index's room** (a ring as long as a match). The queues of the index are
//! reserved for the ring's span when it is made and when [`ReplayRing::set_limits`] takes a
//! longer one, both on the caller's thread: a queue that doubles during the first fill copies
//! every record it holds inside a push, 4 ms for the video queue of a 75 min ring at 240 fps
//! (`tests/steady_state.rs`, the measure test). The room is our own numbers a second
//! of span ([`VIDEO_PER_SEC`], [`AUDIO_PER_SEC`] a track, [`KEYFRAMES_PER_SEC`]): 32 bytes a
//! record, about 12 KiB a second, so 1.5 MB for two minutes and 55 MB for 75 min, close to what
//! doubling reaches at 144 fps. A stream with more packets a second grows its queue as before.

use std::collections::VecDeque;
use std::sync::Arc;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use crate::arena::{Arena, Block, Location};
use crate::snapshot::Snapshot;
use crate::spill::{self, SlotStore, SpillWorker};

/// Whether a video packet starts a GOP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameKind {
    /// A keyframe: decodable on its own, with the sequence header.
    Key,
    /// A frame that depends on the frames before it.
    Delta,
}

/// The audio tracks the ring keeps, one queue each.
pub(crate) const TRACKS: usize = AudioTrackKind::ALL.len();

pub(crate) const fn track_index(track: AudioTrackKind) -> usize {
    match track {
        AudioTrackKind::Game => 0,
        AudioTrackKind::System => 1,
        AudioTrackKind::Microphone => 2,
    }
}

/// One stored packet: its time, where its bytes are, how long it is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PacketRecord {
    pub(crate) pts: Timestamp,
    pub(crate) at: Location,
    pub(crate) len: u32,
    /// Audio packets are all `Key`.
    pub(crate) frame: FrameKind,
}

/// One entry of the keyframe index.
#[derive(Clone, Copy, Debug)]
struct Keyframe {
    pts: Timestamp,
    /// The first keyframe pushed after [`ReplayRing::park`], so a stretch begins here (crate
    /// doc, Stretches). Read it through [`ReplayRing::starts_stretch`], which also counts the
    /// ring's oldest keyframe, whatever its flag says.
    after_park: bool,
}

/// One stretch of the ring (crate doc, Stretches), by its keyframes.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    /// The index in `keyframes` of its first keyframe.
    first: usize,
    /// The index in `keyframes` of the next stretch's first keyframe, or their count.
    next: usize,
    /// The pts of its last video packet; `None` while it is open (the newest stretch of a ring
    /// that is not parked), since the packets still to come belong to it.
    end: Option<Timestamp>,
}

/// The packets a second the index is reserved for (module doc, The index's room): video at
/// the highest frame rate the settings take, an audio track at 48 kHz in packets of 1024
/// samples (46.9 a second) rounded up, and a keyframe a second, as the encoders are set up. A
/// faster stream grows its queue as it fills.
const VIDEO_PER_SEC: u64 = 240;
const AUDIO_PER_SEC: u64 = 50;
const KEYFRAMES_PER_SEC: u64 = 1;
/// What the ring holds past its span: less than one GOP, reserved as two seconds.
const SPAN_MARGIN_SECS: u64 = 2;

/// Smallest and largest arena block in memory mode; between them a block is 1/64 of the budget.
const MIN_BLOCK: u64 = 1 << 20;
const MAX_BLOCK: u64 = 16 << 20;

/// Counters since the ring was created (PL-02). They only grow; [`ReplayRing::clear`] keeps them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingStats {
    pub video_packets: u64,
    pub audio_packets: u64,
    pub gops_evicted: u64,
    /// Packets of every stream removed by eviction.
    pub packets_evicted: u64,
    /// Delta frames dropped because the keyframe they depend on is not in the ring.
    pub dropped_before_keyframe: u64,
    /// Packets whose pts did not rise above the last one of their stream.
    pub dropped_out_of_order: u64,
    /// Packets larger than the whole budget.
    pub dropped_oversize: u64,
    /// Times a single GOP outgrew the budget and the ring started over at the next keyframe.
    pub budget_overflows: u64,
    /// Fresh block allocations: the first fill, replacements for blocks snapshots held, jumbo
    /// packets. Flat after warm-up when no snapshot is open (RS-ENG-02).
    pub blocks_allocated: u64,
    /// Packets larger than a block, each stored in a block of its own.
    pub jumbo_blocks: u64,
    /// Blocks evicted while a snapshot still read them.
    pub blocks_held_by_snapshots: u64,
    pub snapshots: u64,
    /// SSD mode (`crate::spill`): blocks written to the ring file.
    pub blocks_spilled: u64,
    /// SSD mode: times a closed block stayed in RAM because the spill queue was full, no slot
    /// was free or its write failed (`crate::spill`, Overflow).
    pub blocks_kept_in_ram: u64,
    /// SSD mode: of those, the blocks that found no free slot.
    pub slots_exhausted: u64,
    /// SSD mode: writes that failed.
    pub spill_failures: u64,
    /// SSD mode: the time the spill thread's writes took, summed and the slowest.
    pub spill_write_total: TimeSpan,
    pub spill_write_max: TimeSpan,
}

impl RingStats {
    /// SSD mode: the mean time of a write to the ring file; zero before the first.
    pub fn mean_write(&self) -> TimeSpan {
        let writes = i64::try_from(self.blocks_spilled).unwrap_or(i64::MAX).max(1);
        TimeSpan::from_hns(self.spill_write_total.as_hns() / writes)
    }
}

/// The pooled blocks a ring gave up for a smaller budget ([`ReplayRing::set_limits`]). Dropping
/// it frees their RAM, so the caller drops it once it released the ring's lock.
#[must_use = "dropping it frees the blocks; do that outside the ring's lock"]
pub struct Released(Vec<Block>);

impl Released {
    /// The RAM its blocks hold.
    pub fn bytes(&self) -> ByteSize {
        ByteSize::from_bytes(self.0.iter().map(Block::heap).sum())
    }
}

/// The replay buffer: encoded packets of the last `max_span` within a byte budget.
pub struct ReplayRing {
    arena: Arena,
    budget: u64,
    max_span: TimeSpan,
    video: VecDeque<PacketRecord>,
    /// Every keyframe in `video`, oldest first, with its stretch flag.
    keyframes: VecDeque<Keyframe>,
    audio: [VecDeque<PacketRecord>; TRACKS],
    /// Delta frames are dropped until the next keyframe: at the start, and after a video packet
    /// was dropped, since the frames after it reference it.
    awaiting_keyframe: bool,
    /// Parked ([`ReplayRing::park`]) and no keyframe pushed since: the next one begins a stretch.
    parked: bool,
    payload: u64,
    stats: RingStats,
}

impl ReplayRing {
    /// A ring in RAM that keeps at most `budget` bytes of blocks and `max_span` of video (plus
    /// less than one GOP, so a clip of `max_span` can always start at a keyframe).
    pub fn new(budget: ByteSize, max_span: TimeSpan) -> Self {
        let block = memory_block(budget);
        Self::with_arena(Arena::new(block, budget.as_bytes(), None), budget, max_span)
    }

    /// The same ring in SSD mode (`crate::spill`): blocks of `block` (rounded up to
    /// [`crate::SPILL_ALIGN`]) leave RAM for the [`crate::spill_slots`] slots of `store` once
    /// closed. Run the returned worker on a thread of its own.
    pub fn with_spill(
        budget: ByteSize,
        max_span: TimeSpan,
        store: Arc<dyn SlotStore>,
        block: ByteSize,
    ) -> (Self, SpillWorker) {
        let block = spill::aligned_block(block);
        let slots = spill::spill_slots(budget, block);
        let block = usize::try_from(block.as_bytes()).unwrap_or(spill::SPILL_ALIGN);
        let (spill, worker) = spill::pair(store, slots, block);
        let arena = Arena::new(block, budget.as_bytes(), Some(spill));
        (Self::with_arena(arena, budget, max_span), worker)
    }

    fn with_arena(arena: Arena, budget: ByteSize, max_span: TimeSpan) -> Self {
        let mut ring = Self {
            arena,
            budget: budget.as_bytes(),
            max_span,
            video: VecDeque::new(),
            keyframes: VecDeque::new(),
            audio: std::array::from_fn(|_| VecDeque::new()),
            awaiting_keyframe: true,
            parked: false,
            payload: 0,
            stats: RingStats::default(),
        };
        ring.reserve_index();
        ring
    }

    /// Makes room in the index for every packet of `max_span` (module doc). Here, at the
    /// ring's making and with new limits, and so on the caller's thread: a queue that grows
    /// during the first fill of a long ring copies all its records inside a push.
    fn reserve_index(&mut self) {
        let seconds = u64::try_from(self.max_span.as_hns() / HNS_PER_SEC).unwrap_or(0);
        let seconds = seconds.saturating_add(SPAN_MARGIN_SECS);
        let room = |per_sec: u64| usize::try_from(seconds.saturating_mul(per_sec)).ok();
        // A span no address space holds reserves nothing; the queues then grow as they fill.
        let (Some(video), Some(audio), Some(keyframes)) =
            (room(VIDEO_PER_SEC), room(AUDIO_PER_SEC), room(KEYFRAMES_PER_SEC))
        else {
            return;
        };
        // `reserve` counts from the length: the room is for the whole queue.
        let more = |room: usize, len: usize| room.saturating_sub(len);
        self.video.reserve(more(video, self.video.len()));
        self.keyframes.reserve(more(keyframes, self.keyframes.len()));
        for queue in &mut self.audio {
            queue.reserve(more(audio, queue.len()));
        }
    }

    /// Another byte budget and span for the running ring (crate doc, New limits while it runs):
    /// it keeps its packets, evicts down to the new limits at once and reserves the index of a
    /// longer span. In SSD mode the store must
    /// already hold the [`crate::spill_slots`] slots of a larger `budget`.
    pub fn set_limits(&mut self, budget: ByteSize, max_span: TimeSpan) -> Released {
        self.budget = budget.as_bytes();
        self.max_span = max_span;
        self.evict();
        self.reserve_index();
        Released(self.arena.set_budget(self.budget))
    }

    /// Drops every packet and waits for the next keyframe, as a ring made anew would, but keeps
    /// its blocks (pooled), its ring file and its counters: a new generation of the stream
    /// (`bsp-engine`'s `ring`, Generations).
    pub fn clear(&mut self) {
        self.drop_all();
    }

    /// The stream stops here for a while (crate doc, Stretches): the next keyframe pushed begins
    /// a stretch, and until then the newest stretch ends at the newest video packet. Delta frames
    /// before that keyframe are dropped, as at the start. Sets two flags; allocates nothing.
    pub fn park(&mut self) {
        self.parked = true;
        self.awaiting_keyframe = true;
    }

    /// Copies one encoded video packet into the ring and evicts what no longer fits. Packets
    /// arrive in pts order without B-frames, so pts is also the decode order.
    pub fn push_video(&mut self, pts: Timestamp, frame: FrameKind, data: &[u8]) {
        let in_order = self.video.back().is_none_or(|last| pts > last.pts);
        if !in_order {
            self.stats.dropped_out_of_order += 1;
            self.awaiting_keyframe = true;
            return;
        }
        if frame == FrameKind::Delta && self.awaiting_keyframe {
            self.stats.dropped_before_keyframe += 1;
            return;
        }
        let Some(len) = self.storable_len(data) else {
            self.stats.dropped_oversize += 1;
            self.awaiting_keyframe = true;
            return;
        };
        let at = self.arena.write(data);
        self.video.push_back(PacketRecord { pts, at, len, frame });
        if frame == FrameKind::Key {
            self.keyframes.push_back(Keyframe { pts, after_park: self.parked });
            self.awaiting_keyframe = false;
            self.parked = false;
        }
        self.payload += u64::from(len);
        self.stats.video_packets += 1;
        self.evict();
    }

    /// Copies one encoded audio packet of `track` into the ring and evicts what no longer fits.
    pub fn push_audio(&mut self, track: AudioTrackKind, pts: Timestamp, data: &[u8]) {
        let Some(len) = self.storable_len(data) else {
            self.stats.dropped_oversize += 1;
            return;
        };
        let Some(queue) = self.audio.get_mut(track_index(track)) else { return };
        if queue.back().is_some_and(|last| pts <= last.pts) {
            self.stats.dropped_out_of_order += 1;
            return;
        }
        let at = self.arena.write(data);
        queue.push_back(PacketRecord { pts, at, len, frame: FrameKind::Key });
        self.payload += u64::from(len);
        self.stats.audio_packets += 1;
        self.evict();
    }

    /// The packets of the window `start..=end` inside the one stretch that serves `anchor`
    /// (crate doc, Stretches): from the keyframe at or before `start` (the oldest keyframe when
    /// `start` is older), but never before the stretch's first keyframe, up to `end` or the
    /// stretch's last video packet, whichever comes first; video from that keyframe, audio with
    /// pts in the same window. The stretch that serves `anchor` is the one that holds it, else
    /// the first that begins after it and at or before `end`. The snapshot shares the blocks, so
    /// it stays valid while the ring evicts them. `None` when no stretch serves the anchor or
    /// the window ends before the stretch's first keyframe.
    pub fn snapshot(
        &mut self,
        start: Timestamp,
        end: Timestamp,
        anchor: Timestamp,
    ) -> Option<Snapshot> {
        if end < start {
            return None;
        }
        let stretch = self.serving(anchor, end)?;
        let at_or_before = self.keyframes.partition_point(|k| k.pts <= start);
        let from = at_or_before.saturating_sub(1).clamp(stretch.first, stretch.next - 1);
        let first_key = self.keyframes.get(from)?.pts;
        let end = stretch.end.map_or(end, |last| end.min(last));
        if end < first_key {
            return None;
        }
        let video = records_between(&self.video, first_key, end);
        let audio = self.audio.each_ref().map(|queue| records_between(queue, first_key, end));
        let seqs = video.iter().chain(audio.iter().flatten()).map(|r| r.at.seq);
        let first_seq = seqs.clone().min()?;
        let last_seq = seqs.max()?;
        let blocks = self.arena.share(first_seq, last_seq)?;
        self.stats.snapshots += 1;
        let disk = self.arena.disk_access();
        Some(Snapshot::new(blocks, first_seq, video, audio, first_key, disk))
    }

    /// The time the held stretches cover, each from its first keyframe to its last video packet;
    /// the holes between them do not count (crate doc, Stretches). With one stretch: from the
    /// oldest keyframe to the newest video packet.
    pub fn span(&self) -> TimeSpan {
        let mut span = TimeSpan::ZERO;
        let mut first = 0;
        while let Some(start) = self.keyframes.get(first) {
            let stretch = self.stretch(first);
            let last = stretch.end.or_else(|| self.video.back().map(|r| r.pts));
            if let Some(last) = last {
                span = span + last.since(start.pts);
            }
            first = stretch.next;
        }
        span
    }

    /// The packet bytes the ring holds.
    pub fn bytes(&self) -> ByteSize {
        ByteSize::from_bytes(self.payload)
    }

    /// The byte budget it evicts down to: the one it was made with or took last
    /// ([`ReplayRing::set_limits`]).
    pub fn budget(&self) -> ByteSize {
        ByteSize::from_bytes(self.budget)
    }

    /// The RAM of every block the ring owns, in use or pooled. Memory mode: at most the budget
    /// plus one block, plus jumbo blocks in use. SSD mode: the head, the blocks being written and
    /// the pool, plus the blocks the disk could not take (`crate::spill`, Overflow). Blocks only
    /// snapshots still hold are not counted.
    pub fn memory(&self) -> ByteSize {
        ByteSize::from_bytes(self.arena.memory())
    }

    pub fn block_size(&self) -> ByteSize {
        ByteSize::from_bytes(u64::try_from(self.arena.block_size()).unwrap_or(u64::MAX))
    }

    pub fn stats(&self) -> RingStats {
        let counts = self.arena.counts;
        RingStats {
            blocks_allocated: counts.blocks_allocated,
            jumbo_blocks: counts.jumbo_blocks,
            blocks_held_by_snapshots: counts.blocks_held,
            blocks_spilled: counts.blocks_spilled,
            blocks_kept_in_ram: counts.blocks_kept_in_ram,
            slots_exhausted: counts.slots_exhausted,
            spill_failures: counts.spill_failures,
            spill_write_total: counts.spill_write_total,
            spill_write_max: counts.spill_write_max,
            ..self.stats
        }
    }

    /// Whether the keyframe at `index` begins a stretch: the oldest one always does.
    fn starts_stretch(&self, index: usize) -> bool {
        index == 0 || self.keyframes.get(index).is_some_and(|k| k.after_park)
    }

    /// The stretch whose first keyframe is at `first`.
    fn stretch(&self, first: usize) -> Stretch {
        let count = self.keyframes.len();
        let next = (first + 1..count).find(|&i| self.starts_stretch(i)).unwrap_or(count);
        let end = match self.keyframes.get(next) {
            Some(key) => self.last_video_before(key.pts),
            None if self.parked => self.video.back().map(|r| r.pts),
            None => None,
        };
        Stretch { first, next, end }
    }

    /// The stretch that serves a clip anchored at `anchor` whose window ends at `end`: the one
    /// that holds `anchor`, else the first that begins after it and at or before `end`.
    fn serving(&self, anchor: Timestamp, end: Timestamp) -> Option<Stretch> {
        let begins = |i: usize| self.keyframes.get(i).map(|k| k.pts);
        let starts = (0..self.keyframes.len()).filter(|&i| self.starts_stretch(i));
        let after = starts.clone().find(|&i| begins(i).is_some_and(|pts| pts > anchor));
        let holding = starts.take_while(|&i| Some(i) != after).last();
        if let Some(stretch) = holding.map(|first| self.stretch(first))
            && stretch.end.is_none_or(|last| anchor <= last)
        {
            return Some(stretch);
        }
        let first = after.filter(|&i| begins(i).is_some_and(|pts| pts <= end))?;
        Some(self.stretch(first))
    }

    /// The pts of the newest video packet older than `pts`.
    fn last_video_before(&self, pts: Timestamp) -> Option<Timestamp> {
        let before = self.video.partition_point(|r| r.pts < pts);
        self.video.get(before.checked_sub(1)?).map(|r| r.pts)
    }

    fn storable_len(&self, data: &[u8]) -> Option<u32> {
        u32::try_from(data.len()).ok().filter(|&len| u64::from(len) <= self.budget)
    }

    /// Drops whole GOPs, oldest first, while the blocks in use exceed the budget or the oldest
    /// GOP is not needed to cover the newest `max_span`. A GOP covers the time up to the next
    /// keyframe; the last GOP of a stretch only up to its last video packet, since no clip
    /// starts in the hole after it (crate doc, Stretches).
    fn evict(&mut self) {
        loop {
            let over_budget = self.arena.in_use() > self.budget;
            let covered = match self.keyframes.get(1) {
                Some(second) if self.starts_stretch(1) => self.last_video_before(second.pts),
                Some(second) => Some(second.pts),
                None => None,
            };
            let over_span = match (covered, self.video.back()) {
                (Some(covered), Some(newest)) => newest.pts.since(covered) >= self.max_span,
                _ => false,
            };
            if !over_budget && !over_span {
                break;
            }
            if self.keyframes.len() >= 2 {
                self.evict_oldest_gop();
            } else if over_budget {
                self.start_over();
            } else {
                break;
            }
        }
    }

    /// Video from the oldest keyframe up to the next one, and the audio before the next one.
    fn evict_oldest_gop(&mut self) {
        let Some(next_key) = self.keyframes.get(1).map(|k| k.pts) else { return };
        let (mut packets, mut bytes) = pop_older(&mut self.video, next_key);
        for queue in &mut self.audio {
            let (p, b) = pop_older(queue, next_key);
            packets += p;
            bytes += b;
        }
        self.keyframes.pop_front();
        self.payload -= bytes;
        self.stats.packets_evicted += packets;
        self.stats.gops_evicted += 1;
        self.release_blocks();
    }

    /// The one GOP the ring holds outgrew the budget: drop everything and wait for a keyframe.
    fn start_over(&mut self) {
        self.stats.budget_overflows += 1;
        self.drop_all();
    }

    fn drop_all(&mut self) {
        let audio: usize = self.audio.iter().map(VecDeque::len).sum();
        let packets = self.video.len() + audio;
        self.stats.packets_evicted += u64::try_from(packets).unwrap_or(u64::MAX);
        self.video.clear();
        self.keyframes.clear();
        self.audio.iter_mut().for_each(VecDeque::clear);
        self.payload = 0;
        self.awaiting_keyframe = true;
        self.arena.release_all();
    }

    /// Frees the blocks older than the oldest live packet of any stream.
    fn release_blocks(&mut self) {
        let fronts = self.audio.iter().filter_map(VecDeque::front);
        let oldest = self.video.front().into_iter().chain(fronts).map(|r| r.at.seq).min();
        match oldest {
            Some(seq) => self.arena.release_before(seq),
            None => self.arena.release_all(),
        }
    }
}

/// The block size of memory mode for `budget`.
pub(crate) fn memory_block(budget: ByteSize) -> usize {
    let block = (budget.as_bytes() / 64).clamp(MIN_BLOCK, MAX_BLOCK);
    usize::try_from(block).unwrap_or(1 << 20)
}

/// Removes the records with pts before `before` from the front; returns their count and bytes.
fn pop_older(queue: &mut VecDeque<PacketRecord>, before: Timestamp) -> (u64, u64) {
    let (mut packets, mut bytes) = (0, 0);
    while let Some(record) = queue.pop_front_if(|r| r.pts < before) {
        packets += 1;
        bytes += u64::from(record.len);
    }
    (packets, bytes)
}

/// The records with pts in `from..=to`.
fn records_between(
    queue: &VecDeque<PacketRecord>,
    from: Timestamp,
    to: Timestamp,
) -> Vec<PacketRecord> {
    let first = queue.partition_point(|r| r.pts < from);
    let end = queue.partition_point(|r| r.pts <= to).max(first);
    queue.range(first..end).copied().collect()
}
