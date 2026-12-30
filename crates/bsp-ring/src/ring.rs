//! The ring itself: its keyframes, eviction by whole GOPs, stretches, statistics and snapshots.
//! The packets lie in the arena's blocks with their records (`crate::block`); the ring knows
//! only the keyframes, one entry a second. The design and the overflow policy are in the crate
//! doc.

use std::collections::VecDeque;
use std::sync::Arc;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;

use crate::arena::Arena;
use crate::arena::limit::{self, Lost};
use crate::block::{Block, NEVER, VIDEO};
use crate::snapshot::{PacketKind, Snapshot};
use crate::spill::{self, RamLimit, SlotStore, SpillWorker};

/// Whether a video packet starts a GOP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameKind {
    /// A keyframe: decodable on its own, with the sequence header.
    Key,
    /// A frame that depends on the frames before it.
    Delta,
}

/// Why the stream breaks before a stretch (crate doc, Stretches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Break {
    /// [`ReplayRing::park`]: there was nothing to record.
    Parked,
    /// The packets between were given up at SSD mode's RAM limit (`crate::spill`, The limit).
    GivenUp,
}

/// The newest stretch has ended and no keyframe came since: the next one begins a stretch.
#[derive(Clone, Copy, Debug)]
struct Closed {
    why: Break,
    /// The pts of its last video packet.
    end: Option<Timestamp>,
    /// No packet before the one at this pts is whole: a stretch begins after it.
    lost_to: Timestamp,
}

/// Why the ring gives no snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutGap {
    /// It holds nothing the clip could show.
    Nothing,
    /// SSD mode: the clip's moment was given up while the drive had fallen behind, and so was
    /// what led up to it, or it left the ring since (`crate::spill`, The limit).
    GivenUp,
    /// SSD mode: its drive has fallen behind, and the snapshot would hold RAM the ring needs to
    /// go on (`crate::spill`, The limit).
    NoRam,
}

/// One entry of the keyframe index.
#[derive(Clone, Copy, Debug)]
struct Keyframe {
    pts: Timestamp,
    /// The pts of the last video packet before it that a clip can show; `None` for the ring's
    /// first.
    before: Option<Timestamp>,
    /// The break it is the first keyframe after, so a stretch begins here (crate doc,
    /// Stretches). Whether one begins says [`ReplayRing::starts_stretch`], which also counts the
    /// ring's oldest keyframe; why nothing is held before it says this, for that one too.
    after: Option<Break>,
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

/// The keyframes a second their queue is reserved for, as the encoders are set up, over the
/// span and two seconds, more than what the ring holds past it (less than one GOP). A stream
/// with more of them grows the queue as it fills.
const KEYFRAMES_PER_SEC: u64 = 1;
const SPAN_MARGIN_SECS: u64 = 2;

/// The packets a second the lists of their records are reserved for, over the same span: above the
/// 381 of 240 fps with three tracks. Our own number.
const PACKETS_PER_SEC: u64 = 512;

/// Smallest and largest arena block in memory mode; between them a block is 1/64 of the budget.
const MIN_BLOCK: u64 = 1 << 20;
const MAX_BLOCK: u64 = 16 << 20;

/// Counters since the ring was created (PL-02). They only grow; [`ReplayRing::clear`] keeps them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingStats {
    pub video_packets: u64,
    pub audio_packets: u64,
    pub gops_evicted: u64,
    /// Packets of every stream that left with their blocks.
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
    /// SSD mode: times a closed block had to wait in RAM because the spill queue was full, no
    /// slot was free or its write failed (`crate::spill`, The limit).
    pub blocks_kept_in_ram: u64,
    /// SSD mode: of those, the blocks that found no free slot.
    pub slots_exhausted: u64,
    /// SSD mode: writes that failed.
    pub spill_failures: u64,
    /// SSD mode: blocks given up at the RAM limit, and the packets lost with them or without a
    /// block (`crate::spill`, The limit).
    pub blocks_given_up: u64,
    pub packets_given_up: u64,
    /// SSD mode: snapshots refused at the RAM limit.
    pub cuts_refused: u64,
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
    /// Every keyframe a clip may start at, oldest first, with its stretch flag. The blocks may
    /// hold packets older than the first of them: they leave with their block.
    keyframes: VecDeque<Keyframe>,
    /// Delta frames are dropped until the next keyframe: at the start, and after a video packet
    /// was dropped, since the frames after it reference it.
    awaiting_keyframe: bool,
    /// Set while the next keyframe begins a stretch: parked ([`ReplayRing::park`]), or packets
    /// given up.
    closed: Option<Closed>,
    /// Since [`ReplayRing::park`], up to the next keyframe.
    is_parked: bool,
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
    /// closed. All its blocks in RAM, those of snapshots included, stay within `ram` together with
    /// those of every other ring that was given it, whatever the store does (`crate::spill`, The
    /// limit). Run the returned worker on a thread of its own.
    pub fn with_spill(
        budget: ByteSize,
        max_span: TimeSpan,
        store: Arc<dyn SlotStore>,
        (block, ram): (ByteSize, RamLimit),
    ) -> (Self, SpillWorker) {
        let block = spill::aligned_block(block);
        let slots = spill::spill_slots(budget, block);
        let block = usize::try_from(block.as_bytes()).unwrap_or(spill::SPILL_ALIGN);
        let (spill, worker) = spill::pair(store, slots, block);
        let arena = Arena::new(block, budget.as_bytes(), Some((spill, ram)));
        (Self::with_arena(arena, budget, max_span), worker)
    }

    fn with_arena(arena: Arena, budget: ByteSize, max_span: TimeSpan) -> Self {
        let mut ring = Self {
            arena,
            budget: budget.as_bytes(),
            max_span,
            keyframes: VecDeque::new(),
            awaiting_keyframe: true,
            closed: None,
            is_parked: false,
            stats: RingStats::default(),
        };
        ring.reserve_index();
        ring
    }

    /// Makes room for every keyframe of `max_span` and for the lists of the packets' records.
    /// Here, at the ring's making and with new limits, and so on the caller's thread: no later
    /// push grows them.
    fn reserve_index(&mut self) {
        let seconds = u64::try_from(self.max_span.as_hns() / HNS_PER_SEC).unwrap_or(0);
        let seconds = seconds.saturating_add(SPAN_MARGIN_SECS);
        let room = seconds.saturating_mul(KEYFRAMES_PER_SEC);
        // A span no address space holds reserves nothing; the queue then grows as it fills.
        let Ok(room) = usize::try_from(room) else { return };
        self.keyframes.reserve(room.saturating_sub(self.keyframes.len()));
        self.arena.reserve_records(seconds.saturating_mul(PACKETS_PER_SEC));
    }

    /// Another byte budget and span for the running ring (crate doc, New limits while it runs):
    /// it keeps its packets, evicts down to the new limits at once and reserves the keyframes of a
    /// longer span. In SSD mode the store must already hold the [`crate::spill_slots`] slots of a
    /// larger `budget`.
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
    /// before that keyframe are dropped, as at the start. Allocates nothing.
    pub fn park(&mut self) {
        let end = self.newest_video();
        self.closed.get_or_insert(Closed { why: Break::Parked, end, lost_to: NEVER });
        self.awaiting_keyframe = true;
        self.is_parked = true;
    }

    /// Copies one encoded video packet into the ring ([`Self::push_video_with`]).
    pub fn push_video(&mut self, pts: Timestamp, frame: FrameKind, data: &[u8]) {
        self.push_video_with(pts, frame, data.len(), |place| place.copy_from_slice(data));
    }

    /// Puts one encoded video packet of `len` bytes, which `write` fills in, into the ring and
    /// evicts what no longer fits. `write` is not called for a packet the ring does not take.
    /// Packets arrive in pts order without B-frames, so pts is also the decode order.
    pub fn push_video_with(
        &mut self,
        pts: Timestamp,
        frame: FrameKind,
        len: usize,
        write: impl FnOnce(&mut [u8]),
    ) {
        let before = self.newest_video();
        if before.is_some_and(|newest| pts <= newest) {
            self.stats.dropped_out_of_order += 1;
            self.awaiting_keyframe = true;
            return;
        }
        if frame == FrameKind::Delta && self.awaiting_keyframe {
            self.stats.dropped_before_keyframe += 1;
            return;
        }
        if !self.is_storable(len) {
            self.stats.dropped_oversize += 1;
            self.awaiting_keyframe = true;
            return;
        }
        if !self.make_room(pts, len) {
            self.lose(pts);
            return;
        }
        // The room may have cost the group of pictures this frame depends on, and a keyframe
        // begins no stretch among packets that were given up.
        let is_among_lost = self.closed.is_some_and(|closed| pts <= closed.lost_to);
        if (frame == FrameKind::Delta && self.awaiting_keyframe) || is_among_lost {
            self.stats.dropped_before_keyframe += 1;
            return;
        }
        self.arena.write(PacketKind::Video(frame), pts, len, write);
        if frame == FrameKind::Key {
            let closed = self.closed.take();
            let before = closed.map_or(before, |closed| closed.end);
            self.keyframes.push_back(Keyframe { pts, before, after: closed.map(|c| c.why) });
            self.awaiting_keyframe = false;
            self.is_parked = false;
        }
        self.stats.video_packets += 1;
        self.evict();
    }

    /// Copies one encoded audio packet of `track` into the ring and evicts what no longer fits.
    pub fn push_audio(&mut self, track: AudioTrackKind, pts: Timestamp, data: &[u8]) {
        if !self.is_storable(data.len()) {
            self.stats.dropped_oversize += 1;
            return;
        }
        let kind = PacketKind::Audio(track);
        if pts <= self.arena.newest_of(kind.stream()) {
            self.stats.dropped_out_of_order += 1;
            return;
        }
        if !self.make_room(pts, data.len()) {
            self.lose(pts);
            return;
        }
        self.arena.write(kind, pts, data.len(), |place| place.copy_from_slice(data));
        self.stats.audio_packets += 1;
        self.evict();
    }

    /// The packets of the window `start..=end` inside the one stretch that serves `anchor`
    /// (crate doc, Stretches): from the keyframe at or before `start` (the oldest keyframe when
    /// `start` is older), but never before the stretch's first keyframe, up to `end` or the
    /// stretch's last video packet, whichever comes first; video from that keyframe, audio with
    /// pts in the same window. The stretch that holds `anchor` serves it; an anchor in a hole takes
    /// the one after it, or the one before it where packets were given up. The snapshot shares the
    /// blocks, so it stays valid while the ring evicts them. [`CutGap::Nothing`] when no stretch
    /// serves the anchor or the window ends before the stretch's first keyframe, and
    /// [`CutGap::GivenUp`] when the drive is why.
    pub fn snapshot(
        &mut self,
        start: Timestamp,
        end: Timestamp,
        anchor: Timestamp,
    ) -> Result<Snapshot, CutGap> {
        let (first_key, end) = self.window(start, end, anchor)?;
        let window = self.arena.share((first_key, end), self.is_parked)?;
        self.stats.snapshots += 1;
        Ok(Snapshot::new(window, first_key, self.arena.disk_access()))
    }

    /// The pts of the keyframe a clip begins at and its end ([`ReplayRing::snapshot`]).
    fn window(
        &self,
        start: Timestamp,
        end: Timestamp,
        anchor: Timestamp,
    ) -> Result<(Timestamp, Timestamp), CutGap> {
        if end < start {
            return Err(CutGap::Nothing);
        }
        let stretch = self.serving(anchor, (start, end))?;
        let at_or_before = self.keyframes.partition_point(|k| k.pts <= start);
        let from = at_or_before.saturating_sub(1).clamp(stretch.first, stretch.next - 1);
        let first_key = self.keyframes.get(from).ok_or(CutGap::Nothing)?.pts;
        let end = stretch.end.map_or(end, |last| end.min(last));
        if end >= first_key { Ok((first_key, end)) } else { Err(CutGap::Nothing) }
    }

    /// The time the held stretches cover, each from its first keyframe to its last video packet;
    /// the holes between them do not count (crate doc, Stretches). With one stretch: from the
    /// oldest keyframe to the newest video packet.
    pub fn span(&self) -> TimeSpan {
        let mut span = TimeSpan::ZERO;
        let mut first = 0;
        while let Some(start) = self.keyframes.get(first) {
            let stretch = self.stretch(first);
            let last = stretch.end.or_else(|| self.newest_video());
            if let Some(last) = last {
                span = span + last.since(start.pts);
            }
            first = stretch.next;
        }
        span
    }

    /// The packet bytes of the ring's blocks. The oldest block may still hold packets of the GOP
    /// evicted last.
    pub fn bytes(&self) -> ByteSize {
        ByteSize::from_bytes(self.arena.payload())
    }

    /// The byte budget it evicts down to: the one it was made with or took last
    /// ([`ReplayRing::set_limits`]).
    pub fn budget(&self) -> ByteSize {
        ByteSize::from_bytes(self.budget)
    }

    /// The RAM of every block the ring owns, in use or pooled. Memory mode: at most the budget
    /// plus one block, plus jumbo blocks in use. SSD mode: the head, the blocks being written and
    /// the pool, plus the blocks that wait for the disk (`crate::spill`, The limit). Blocks only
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
            blocks_given_up: counts.blocks_given_up,
            packets_given_up: self.stats.packets_given_up + counts.packets_given_up,
            cuts_refused: counts.cuts_refused,
            spill_write_total: counts.spill_write_total,
            spill_write_max: counts.spill_write_max,
            ..self.stats
        }
    }

    /// Whether the keyframe at `index` begins a stretch: the oldest one always does.
    fn starts_stretch(&self, index: usize) -> bool {
        index == 0 || self.keyframes.get(index).is_some_and(|k| k.after.is_some())
    }

    /// The stretch whose first keyframe is at `first`.
    fn stretch(&self, first: usize) -> Stretch {
        let count = self.keyframes.len();
        let next = (first + 1..count).find(|&i| self.starts_stretch(i)).unwrap_or(count);
        let end = match self.keyframes.get(next) {
            Some(key) => key.before,
            None => self.closed.and_then(|closed| closed.end),
        };
        Stretch { first, next, end }
    }

    /// The stretch that serves a clip anchored at `anchor` whose window is `start..=end`: the one
    /// that holds `anchor`. An anchor in a hole takes the first that begins after it and at or
    /// before `end`, since a parked ring missed nothing; where packets were given up, the footage
    /// after the hole is another moment's, and the clip shows the way up to it instead: the
    /// stretch before, when the window reaches into it. So it is too when that stretch has left the
    /// ring and the hole is what its oldest keyframe follows.
    fn serving(
        &self,
        anchor: Timestamp,
        (start, end): (Timestamp, Timestamp),
    ) -> Result<Stretch, CutGap> {
        let begins = |i: usize| self.keyframes.get(i).map(|k| k.pts);
        let starts = (0..self.keyframes.len()).filter(|&i| self.starts_stretch(i));
        let after = starts.clone().find(|&i| begins(i).is_some_and(|pts| pts > anchor));
        let holding = starts.take_while(|&i| Some(i) != after).last();
        let why = match after {
            Some(i) => self.keyframes.get(i).and_then(|key| key.after),
            None => self.closed.map(|closed| closed.why),
        };
        if let Some(stretch) = holding.map(|first| self.stretch(first))
            && stretch
                .end
                .is_none_or(|last| anchor <= last || (why == Some(Break::GivenUp) && start <= last))
        {
            return Ok(stretch);
        }
        if why == Some(Break::GivenUp) {
            return Err(CutGap::GivenUp);
        }
        let first = after.filter(|&i| begins(i).is_some_and(|pts| pts <= end));
        first.map(|first| self.stretch(first)).ok_or(CutGap::Nothing)
    }

    /// Makes sure that SSD mode's RAM limit has room for a packet of `len` bytes at `pts`: what
    /// waits for a drive that has fallen behind is given up, oldest first, whole groups of
    /// pictures with their sound (`crate::spill`, The limit). `false`, with nothing given up, when
    /// all of it would not be enough.
    fn make_room(&mut self, pts: Timestamp, len: usize) -> bool {
        self.arena.take_completions();
        let short = limit::short_of(&self.arena, pts, len);
        if short == 0 {
            return true;
        }
        if limit::reclaimable(&mut self.arena) < short {
            return false;
        }
        while limit::short_of(&self.arena, pts, len) > 0 {
            if !self.give_up_oldest() {
                return false;
            }
        }
        true
    }

    /// Gives up the oldest group that waits in RAM; `false` when there is none.
    fn give_up_oldest(&mut self) -> bool {
        let keyframes = &self.keyframes;
        let next_key = |lost_to: Timestamp| {
            let next = keyframes.partition_point(|key| key.pts <= lost_to);
            keyframes.get(next).map(|key| key.pts)
        };
        let Some(lost) = limit::give_up(&mut self.arena, next_key) else { return false };
        self.cut_out(lost);
        true
    }

    /// The RAM this ring holds of what the rings of its drive share (`crate::spill`, Several rings);
    /// `None` in memory mode, which takes nothing of it.
    pub fn owned(&mut self) -> Option<ByteSize> {
        self.arena.take_completions();
        limit::owned(&self.arena).map(ByteSize::from_bytes)
    }

    /// Another ring, which holds `owned`, takes over from this parked one (`crate::spill`, Several
    /// rings): gives up what waits here for the drive, oldest first, until all the others together
    /// hold at most half the RAM they may. Frees it under the caller's lock, which no push waits
    /// for.
    pub fn make_way(&mut self, owned: ByteSize) {
        self.arena.take_completions();
        while limit::is_past_half(&self.arena, owned.as_bytes()) {
            // What was given up goes to the pool first.
            if !self.arena.empty_pool() && !self.give_up_oldest() {
                return;
            }
        }
    }

    /// Takes the time of `lost` out of the stretches: the one it lies in ends at the last frame
    /// before it, and the next begins at the first keyframe after it, or at the next one pushed.
    fn cut_out(&mut self, lost: Lost) {
        let from = self.keyframes.partition_point(|key| key.pts < lost.from);
        let next = self.keyframes.partition_point(|key| key.pts <= lost.to);
        // A hole that ends inside `lost` or right after it began earlier: the frames between are
        // gone already.
        let known = self.keyframes.range(from..).take(next + 1 - from).map(|key| key.before);
        let newest = self.arena.newest_before(VIDEO, lost.from);
        let end = known.chain([newest]).flatten().min();
        self.keyframes.drain(from..next);
        if let Some(key) = self.keyframes.get_mut(from) {
            key.before = end;
            key.after = Some(Break::GivenUp);
            return;
        }
        let already = self.closed.and_then(|closed| closed.end);
        let end = already.into_iter().chain(end).min();
        self.closed = Some(Closed { why: Break::GivenUp, end, lost_to: lost.to });
        self.awaiting_keyframe = true;
    }

    /// The packet at `pts` found no room: the newest stretch ends before it.
    fn lose(&mut self, pts: Timestamp) {
        self.stats.packets_given_up += 1;
        self.cut_out(Lost { from: pts, to: pts });
    }

    /// The time the ring lost at SSD mode's RAM limit, as long as the holes are in it: each from
    /// the last frame before it to the next keyframe, the newest up to the newest packet. Of one
    /// whose footage before it has left the ring, what lies in the newest `max_span`.
    pub fn given_up(&self) -> TimeSpan {
        let oldest = self.newest_video().map_or(NEVER, |newest| newest - self.max_span);
        let holes = self.keyframes.iter().enumerate();
        let holes = holes.filter(|(_, key)| key.after == Some(Break::GivenUp));
        let held = holes.filter_map(|(index, key)| {
            let from = if index == 0 { key.before?.max(oldest) } else { key.before? };
            (key.pts > from).then(|| key.pts.since(from))
        });
        let open = self.closed.filter(|closed| closed.why == Break::GivenUp);
        let open = open.and_then(|closed| Some(closed.lost_to.since(closed.end?)));
        held.chain(open).fold(TimeSpan::ZERO, |sum, hole| sum + hole)
    }

    /// The pts of the newest video packet; `None` in an empty ring.
    pub fn newest_video(&self) -> Option<Timestamp> {
        Some(self.arena.newest_of(VIDEO)).filter(|newest| *newest != NEVER)
    }

    /// The pts of the newest packet of `track`; `None` before its first.
    pub fn newest_audio(&self, track: AudioTrackKind) -> Option<Timestamp> {
        let newest = self.arena.newest_of(PacketKind::Audio(track).stream());
        Some(newest).filter(|newest| *newest != NEVER)
    }

    fn is_storable(&self, len: usize) -> bool {
        u32::try_from(len).is_ok_and(|len| u64::from(len) <= self.budget)
    }

    /// Drops whole GOPs, oldest first, while the blocks in use exceed the budget or the oldest
    /// GOP is not needed to cover the newest `max_span`. A GOP covers the time up to the next
    /// keyframe; the last GOP of a stretch only up to its last video packet, since no clip
    /// starts in the hole after it (crate doc, Stretches).
    fn evict(&mut self) {
        loop {
            let over_budget = self.arena.in_use() > self.budget;
            let covered = match self.keyframes.get(1) {
                Some(second) if self.starts_stretch(1) => second.before,
                Some(second) => Some(second.pts),
                None => None,
            };
            let over_span = match (covered, self.newest_video()) {
                (Some(covered), Some(newest)) => newest.since(covered) >= self.max_span,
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

    /// Forgets the oldest keyframe and frees the blocks whose packets are all older than the next
    /// one: the video up to it and the audio before it.
    fn evict_oldest_gop(&mut self) {
        let Some(next_key) = self.keyframes.get(1).map(|k| k.pts) else { return };
        self.keyframes.pop_front();
        self.stats.gops_evicted += 1;
        self.stats.packets_evicted += self.arena.release_before(next_key);
    }

    /// The one GOP the ring holds outgrew the budget: drop everything and wait for a keyframe.
    fn start_over(&mut self) {
        self.stats.budget_overflows += 1;
        self.drop_all();
    }

    fn drop_all(&mut self) {
        self.keyframes.clear();
        self.closed = None;
        self.awaiting_keyframe = true;
        self.stats.packets_evicted += self.arena.release_all();
    }
}

/// The block size of memory mode for `budget`.
pub(crate) fn memory_block(budget: ByteSize) -> usize {
    let block = (budget.as_bytes() / 64).clamp(MIN_BLOCK, MAX_BLOCK);
    usize::try_from(block).unwrap_or(1 << 20)
}
