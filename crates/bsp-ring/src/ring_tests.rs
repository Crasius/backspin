//! Must-tests of the ring (rule `testing`, Ring and byte pipelines): synthetic packets in memory,
//! a 144 fps video stream with one-second GOPs and three AAC-like audio tracks, each test in
//! memory mode and in SSD mode with its ring file in RAM. The SSD mode's own cases are
//! in `spill_tests`.

use std::io;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, ManualClock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};

use super::*;
use crate::ring::memory_block;

const FPS: i64 = 144;
pub(crate) const GOP: i64 = 144;
/// AAC-LC: 1024 samples per packet at 48 kHz.
const AUDIO_PACKET_SAMPLES: i64 = 1024;

pub(crate) fn video_pts(frame: i64) -> Timestamp {
    Timestamp::from_hns(frame * HNS_PER_SEC / FPS)
}

pub(crate) fn audio_pts(packet: i64) -> Timestamp {
    Timestamp::from_hns(packet * AUDIO_PACKET_SAMPLES * HNS_PER_SEC / 48_000)
}

fn salt(kind: PacketKind) -> u64 {
    u64::try_from(kind.stream()).unwrap()
}

/// The bytes of the packet of `kind` at `pts`, so every packet can be checked after a snapshot:
/// a pattern of period 251 that depends on both, doubled into place so a debug build fills
/// gigabytes quickly.
fn fill(kind: PacketKind, pts: Timestamp, len: usize, out: &mut Vec<u8>) {
    const PERIOD: usize = 251;
    let seed = u64::try_from(pts.as_hns()).unwrap().wrapping_mul(2_654_435_761) ^ salt(kind);
    out.clear();
    out.extend((0..PERIOD.min(len)).map(|i| {
        let mixed = seed.wrapping_add(u64::try_from(i).unwrap() * 31);
        u8::try_from(mixed % 251).unwrap()
    }));
    while out.len() < len {
        // Every copy starts at a multiple of the period, so the pattern continues.
        let n = (len - out.len()).min(out.len());
        out.extend_from_within(..n);
    }
}

/// Where the ring under test keeps its closed blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Memory,
    Ssd,
}

/// The RAM limit of the tests' rings in SSD mode, in blocks.
const RAM_BLOCKS: u64 = 24;

pub(crate) const MODES: [Mode; 2] = [Mode::Memory, Mode::Ssd];

/// The ring file of the tests: slots in RAM, which take only the aligned transfers an
/// unbuffered file takes.
pub(crate) struct MemoryStore {
    slots: Vec<Mutex<Vec<u8>>>,
    /// Every write fails while set.
    pub(crate) failing: AtomicBool,
    /// The slots of the failed writes, in order.
    pub(crate) failed: Mutex<Vec<u32>>,
}

impl MemoryStore {
    fn new(slots: u32) -> Arc<Self> {
        let slots = (0..slots).map(|_| Mutex::new(Vec::new())).collect();
        Arc::new(Self { slots, failing: AtomicBool::new(false), failed: Mutex::default() })
    }

    /// The slots that were written at least once.
    pub(crate) fn written(&self) -> usize {
        let written = |slot: &&Mutex<Vec<u8>>| {
            !slot.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
        };
        self.slots.iter().filter(written).count()
    }

    fn slot(&self, slot: u32) -> io::Result<&Mutex<Vec<u8>>> {
        let slot = self.slots.get(usize::try_from(slot).map_err(io::Error::other)?);
        slot.ok_or_else(|| io::Error::other("a slot past the end of the file"))
    }
}

fn check_aligned(bytes: &[u8]) -> io::Result<()> {
    let aligned = bytes.as_ptr().align_offset(SPILL_ALIGN) == 0;
    if aligned && bytes.len().is_multiple_of(SPILL_ALIGN) {
        Ok(())
    } else {
        Err(io::Error::other("an unaligned transfer"))
    }
}

impl SlotStore for MemoryStore {
    fn write(&self, slot: u32, bytes: &[u8]) -> io::Result<()> {
        if self.failing.load(Ordering::Relaxed) {
            self.failed.lock().unwrap_or_else(PoisonError::into_inner).push(slot);
            return Err(io::Error::other("the disk is gone"));
        }
        check_aligned(bytes)?;
        let mut stored = self.slot(slot)?.lock().unwrap_or_else(PoisonError::into_inner);
        stored.clear();
        stored.extend_from_slice(bytes);
        Ok(())
    }

    fn read(&self, slot: u32, buf: &mut [u8]) -> io::Result<()> {
        check_aligned(buf)?;
        let stored = self.slot(slot)?.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = stored.get(..buf.len()).ok_or_else(|| io::Error::other("an unwritten slot"))?;
        buf.copy_from_slice(bytes);
        Ok(())
    }
}

/// A ring under test. In SSD mode its spill worker runs on the test's thread: after every frame
/// it writes each block handed to it, unless the test stalled it.
pub(crate) struct TestRing {
    ring: ReplayRing,
    worker: Option<SpillWorker>,
    pub(crate) store: Option<Arc<MemoryStore>>,
    pub(crate) stalled: bool,
    pub(crate) mode: Mode,
    /// The most RAM it may hold, whatever its drive does: SSD mode's limit.
    pub(crate) ram: ByteSize,
    /// What it and the rings beside it count against that.
    pub(crate) limit: RamLimit,
}

impl TestRing {
    /// In SSD mode with memory mode's block size, so both modes evict alike.
    pub(crate) fn new(mode: Mode, budget: ByteSize, max_span: TimeSpan) -> Self {
        match mode {
            Mode::Memory => {
                let ring = ReplayRing::new(budget, max_span);
                let limit = RamLimit::new(budget);
                Self { ring, worker: None, store: None, stalled: false, mode, ram: budget, limit }
            }
            Mode::Ssd => Self::with_room(mode, budget, max_span, budget),
        }
    }

    /// [`TestRing::new`] whose ring file in SSD mode already has the slots of a ring of `room`,
    /// as the engine's file has before the ring takes a larger budget.
    pub(crate) fn with_room(
        mode: Mode,
        budget: ByteSize,
        max_span: TimeSpan,
        room: ByteSize,
    ) -> Self {
        if mode == Mode::Memory {
            return Self::new(mode, budget, max_span);
        }
        let store = MemoryStore::new(spill_slots(room, block_of(budget)));
        let shared = Arc::clone(&store);
        let limit = RamLimit::new(ram_of(budget));
        let (ring, worker) = Self::over(shared, (budget, max_span), &limit);
        Self { worker: Some(worker), store: Some(store), stalled: false, ..ring }
    }

    /// A ring in SSD mode over `store` that shares `limit`, for a test that runs its worker itself.
    pub(crate) fn over(
        store: Arc<dyn SlotStore>,
        (budget, max_span): (ByteSize, TimeSpan),
        limit: &RamLimit,
    ) -> (Self, SpillWorker) {
        let (block, ram) = (block_of(budget), ram_of(budget));
        let (ring, worker) =
            ReplayRing::with_spill(budget, max_span, store, (block, limit.clone()));
        let (mode, limit) = (Mode::Ssd, limit.clone());
        (Self { ring, worker: None, store: None, stalled: true, mode, ram, limit }, worker)
    }

    /// Writes every block handed to the spill worker, unless stalled.
    pub(crate) fn settle(&self) {
        if let Some(worker) = &self.worker
            && !self.stalled
        {
            let clock = ManualClock::default();
            while worker.try_step(&clock, |_, _| {}) {}
        }
    }

    /// The most RAM the ring may hold while its disk keeps up: memory mode's budget plus one
    /// block; in SSD mode the head, a full spill queue, the block under its write and one spare,
    /// each with its alignment padding.
    pub(crate) fn ram_limit(&self, budget: ByteSize) -> u64 {
        let block = self.ring.block_size().as_bytes();
        match self.mode {
            Mode::Memory => budget.as_bytes() + block,
            Mode::Ssd => (u64::try_from(SPILL_QUEUE).unwrap() + 3) * heap(block),
        }
    }
}

/// The block size of the tests' rings in SSD mode, memory mode's.
fn block_of(budget: ByteSize) -> ByteSize {
    ByteSize::from_bytes(u64::try_from(memory_block(budget)).unwrap())
}

/// The RAM limit of the tests' rings in SSD mode.
pub(crate) fn ram_of(budget: ByteSize) -> ByteSize {
    ByteSize::from_bytes(RAM_BLOCKS * heap(block_of(budget).as_bytes()))
}

/// A block's heap bytes in SSD mode, its alignment padding included.
pub(crate) fn heap(block: u64) -> u64 {
    block + u64::try_from(SPILL_ALIGN).unwrap()
}

impl Deref for TestRing {
    type Target = ReplayRing;

    fn deref(&self) -> &ReplayRing {
        &self.ring
    }
}

impl DerefMut for TestRing {
    fn deref_mut(&mut self) -> &mut ReplayRing {
        &mut self.ring
    }
}

/// Pushes a synthetic stream: video frames in order, each audio track's packets up to the frame.
pub(crate) struct Feeder {
    frame: i64,
    audio: i64,
    pub(crate) key_len: usize,
    delta_len: usize,
    audio_len: usize,
    buf: Vec<u8>,
}

impl Feeder {
    pub(crate) fn new(key_len: usize, delta_len: usize, audio_len: usize) -> Self {
        let buf = Vec::with_capacity(key_len.max(delta_len).max(audio_len));
        Self { frame: 0, audio: 0, key_len, delta_len, audio_len, buf }
    }

    /// A stream of `bitrate` with keyframes five times a delta frame and 160 kbps audio tracks.
    pub(crate) fn at_bitrate(bitrate: Bitrate) -> Self {
        let per_gop = bitrate.bytes_over(TimeSpan::from_secs(1)).as_bytes();
        let delta = usize::try_from(per_gop / u64::try_from(GOP + 4).unwrap()).unwrap();
        let audio = usize::try_from(160_000 / 8 * AUDIO_PACKET_SAMPLES / 48_000).unwrap();
        Self::new(delta * 5, delta, audio)
    }

    pub(crate) fn push(&mut self, ring: &mut TestRing, frames: i64) {
        for _ in 0..frames {
            self.push_frame(ring);
        }
    }

    pub(crate) fn push_frame(&mut self, ring: &mut TestRing) {
        let pts = video_pts(self.frame);
        let (frame, len) = if self.frame % GOP == 0 {
            (FrameKind::Key, self.key_len)
        } else {
            (FrameKind::Delta, self.delta_len)
        };
        fill(PacketKind::Video(frame), pts, len, &mut self.buf);
        ring.push_video(pts, frame, &self.buf);
        while audio_pts(self.audio) <= pts {
            let apts = audio_pts(self.audio);
            for track in AudioTrackKind::ALL {
                fill(PacketKind::Audio(track), apts, self.audio_len, &mut self.buf);
                ring.push_audio(track, apts, &self.buf);
            }
            self.audio += 1;
        }
        self.frame += 1;
        ring.settle();
    }

    pub(crate) fn newest(&self) -> Timestamp {
        video_pts(self.frame - 1)
    }

    /// Parks the ring and continues the stream at `frame` (a keyframe), as a resume does: the
    /// audio starts half a second before it, since a resume starts the audio first.
    fn park_and_resume_at(&mut self, ring: &mut TestRing, frame: i64) {
        ring.park();
        self.frame = frame;
        let audio_start = video_pts(frame) - TimeSpan::from_millis(500);
        while audio_pts(self.audio) < audio_start {
            self.audio += 1;
        }
    }
}

/// Every packet's bytes are the ones pushed for its stream and pts.
pub(crate) fn assert_intact(snapshot: &Snapshot) {
    let mut expected = Vec::new();
    let mut reader = snapshot.reader();
    for packet in snapshot {
        let data = reader.data(&packet).unwrap();
        fill(packet.kind, packet.pts, data.len(), &mut expected);
        assert_eq!(data.len(), usize::try_from(packet.len).unwrap());
        assert_eq!(data, expected.as_slice(), "{:?} at {:?}", packet.kind, packet.pts);
    }
}

pub(crate) fn everything(ring: &mut ReplayRing) -> Snapshot {
    ring.snapshot(
        Timestamp::from_hns(0),
        Timestamp::from_hns(i64::MAX),
        Timestamp::from_hns(i64::MAX),
    )
    .unwrap()
}

pub(crate) fn is_gop_start(pts: Timestamp) -> bool {
    (0..1000).any(|gop| video_pts(gop * GOP) == pts)
}

#[test]
fn evicts_whole_gops_to_stay_within_its_budget() {
    for mode in MODES {
        let budget = ByteSize::from_mib(6);
        let mut ring = TestRing::new(mode, budget, TimeSpan::from_secs(600));
        let limit = ring.ram_limit(budget);
        let mut feeder = Feeder::new(40_000, 8_000, 400);
        for _ in 0..30 * GOP {
            feeder.push_frame(&mut ring);
            assert!(ring.memory().as_bytes() <= limit, "{mode:?}");
        }
        let stats = ring.stats();
        assert!(stats.gops_evicted > 10, "{mode:?} {stats:?}");
        let snapshot = everything(&mut ring);
        assert!(is_gop_start(snapshot.start()), "{mode:?} starts at {:?}", snapshot.start());
        let first = snapshot.iter().next().unwrap();
        assert_eq!(first.kind, PacketKind::Video(FrameKind::Key));
        // The budget, not the span, limits it: 6 MiB of a 1.24 MB/s stream are about 5 s.
        assert!(ring.span() < TimeSpan::from_secs(6), "{mode:?} {}", ring.span());
    }
}

#[test]
fn packets_survive_wrap_around_of_the_arena() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_mib(4), TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(60_000, 12_000, 500);
        feeder.push(&mut ring, 20 * GOP);
        let warm = ring.stats();
        feeder.push(&mut ring, 40 * GOP + 71);
        let after = ring.stats();
        // The blocks (and in SSD mode the slots) were reused many times over, not allocated anew.
        assert_eq!(after.blocks_allocated, warm.blocks_allocated, "{mode:?}");
        assert!(after.gops_evicted >= warm.gops_evicted + 39, "{mode:?} {after:?}");
        let snapshot = everything(&mut ring);
        assert!(snapshot.packet_count() > 100, "{mode:?}");
        assert_intact(&snapshot);
    }
}

#[test]
fn snapshot_starts_at_the_keyframe_at_or_before_its_start() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(20_000, 4_000, 300);
        feeder.push(&mut ring, 10 * GOP);

        let mid_gop = video_pts(4 * GOP + 50);
        let snapshot = ring.snapshot(mid_gop, video_pts(7 * GOP), video_pts(7 * GOP)).unwrap();
        assert_eq!(snapshot.start(), video_pts(4 * GOP), "{mode:?}");
        assert_eq!(snapshot.iter().next().unwrap().kind, PacketKind::Video(FrameKind::Key));

        let on_key =
            ring.snapshot(video_pts(6 * GOP), video_pts(7 * GOP), video_pts(7 * GOP)).unwrap();
        assert_eq!(on_key.start(), video_pts(6 * GOP), "{mode:?}");

        // Older than the ring: from its oldest keyframe.
        let older = ring
            .snapshot(Timestamp::from_hns(-HNS_PER_SEC), video_pts(GOP), video_pts(GOP))
            .unwrap();
        assert_eq!(older.start(), video_pts(0), "{mode:?}");

        let backwards = ring.snapshot(video_pts(5 * GOP), video_pts(4 * GOP), video_pts(4 * GOP));
        assert!(backwards.is_err(), "{mode:?}: end before start");
    }
}

#[test]
fn snapshot_of_a_window_older_than_the_ring_is_none() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(3));
        let mut feeder = Feeder::new(20_000, 4_000, 300);
        feeder.push(&mut ring, 10 * GOP);
        assert!(ring.snapshot(video_pts(0), video_pts(GOP), video_pts(GOP)).is_err(), "{mode:?}");
        let mut empty = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(3));
        assert!(empty.snapshot(video_pts(0), video_pts(GOP), video_pts(GOP)).is_err(), "{mode:?}");
    }
}

#[test]
fn snapshot_audio_is_aligned_to_its_window_and_merged_in_pts_order() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(20_000, 4_000, 300);
        feeder.push(&mut ring, 10 * GOP);
        let end = video_pts(5 * GOP + 10);
        let snapshot = ring.snapshot(video_pts(3 * GOP + 20), end, end).unwrap();
        let start = snapshot.start();
        assert_eq!(start, video_pts(3 * GOP), "{mode:?}");

        let packets: Vec<_> = snapshot.iter().collect();
        assert!(packets.windows(2).all(|w| w[0].pts <= w[1].pts), "{mode:?}: pts order");
        assert!(packets.iter().all(|p| p.pts >= start && p.pts <= end), "{mode:?}");
        for track in AudioTrackKind::ALL {
            let audio: Vec<_> = packets
                .iter()
                .filter(|p| p.kind == PacketKind::Audio(track))
                .map(|p| p.pts)
                .collect();
            // Every audio packet of the window is there, none from outside it.
            let expected: Vec<_> =
                (0..2000).map(audio_pts).filter(|&pts| pts >= start && pts <= end).collect();
            assert_eq!(audio, expected, "{mode:?} {track:?}");
        }
        let video = packets.iter().filter(|p| matches!(p.kind, PacketKind::Video(_))).count();
        assert_eq!(video, usize::try_from(2 * GOP + 11).unwrap(), "{mode:?}");
        assert_eq!(snapshot.packet_count(), packets.len(), "{mode:?}");
        assert_eq!(snapshot.end(), end, "{mode:?}");
        assert_intact(&snapshot);
    }
}

#[test]
fn snapshot_survives_eviction_of_its_range() {
    for mode in MODES {
        let budget = ByteSize::from_mib(4);
        let mut ring = TestRing::new(mode, budget, TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(60_000, 12_000, 500);
        feeder.push(&mut ring, 3 * GOP + 17);
        // Up to the newest packet, so the snapshot shares the block the ring writes into.
        let snapshot = ring.snapshot(video_pts(0), feeder.newest(), feeder.newest()).unwrap();
        let count = snapshot.packet_count();

        feeder.push(&mut ring, 20 * GOP);
        let stats = ring.stats();
        assert!(stats.blocks_held_by_snapshots > 0, "{mode:?} {stats:?}");
        let gone = ring.snapshot(video_pts(0), video_pts(GOP), video_pts(GOP));
        assert!(gone.is_err(), "{mode:?}: the range left the ring");
        assert_eq!(snapshot.packet_count(), count, "{mode:?}");
        assert_intact(&snapshot);

        drop(snapshot);
        feeder.push(&mut ring, 5 * GOP);
        assert!(ring.memory().as_bytes() <= ring.ram_limit(budget), "{mode:?}");
        assert_intact(&everything(&mut ring));
    }
}

#[test]
fn delta_frames_without_their_keyframe_are_dropped() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(600));
        let data = [7_u8; 100];
        ring.push_video(video_pts(0), FrameKind::Delta, &data);
        ring.push_video(video_pts(1), FrameKind::Delta, &data);
        ring.push_video(video_pts(2), FrameKind::Key, &data);
        ring.push_video(video_pts(3), FrameKind::Delta, &data);
        // A packet out of order breaks the chain until the next keyframe.
        ring.push_video(video_pts(3), FrameKind::Delta, &data);
        ring.push_video(video_pts(4), FrameKind::Delta, &data);
        ring.push_video(video_pts(5), FrameKind::Key, &data);
        let stats = ring.stats();
        assert_eq!(stats.dropped_before_keyframe, 3, "{mode:?}");
        assert_eq!(stats.dropped_out_of_order, 1, "{mode:?}");
        assert_eq!(stats.video_packets, 3, "{mode:?}");
        assert_eq!(ring.span(), video_pts(5).since(video_pts(2)), "{mode:?}");
    }
}

#[test]
fn a_packet_larger_than_a_block_is_stored_whole() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_mib(64), TimeSpan::from_secs(600));
        let block = usize::try_from(ring.block_size().as_bytes()).unwrap();
        let mut buf = Vec::new();
        let big = PacketKind::Video(FrameKind::Key);
        fill(big, video_pts(0), block + 12_345, &mut buf);
        ring.push_video(video_pts(0), FrameKind::Key, &buf);
        fill(PacketKind::Video(FrameKind::Delta), video_pts(1), 900, &mut buf);
        ring.push_video(video_pts(1), FrameKind::Delta, &buf);
        ring.settle();
        assert_eq!(ring.stats().jumbo_blocks, 1, "{mode:?}");
        let snapshot = everything(&mut ring);
        let first = snapshot.iter().next().unwrap();
        assert_eq!(first.len, u32::try_from(block + 12_345).unwrap(), "{mode:?}");
        assert_intact(&snapshot);
    }
}

#[test]
fn a_gop_larger_than_the_budget_starts_the_ring_over_at_the_next_keyframe() {
    for mode in MODES {
        let budget = ByteSize::from_mib(2);
        let mut ring = TestRing::new(mode, budget, TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(100_000, 50_000, 300);
        feeder.push(&mut ring, GOP + 1);
        let stats = ring.stats();
        assert!(stats.budget_overflows >= 1, "{mode:?} {stats:?}");
        assert!(stats.dropped_before_keyframe > 0, "{mode:?}");
        assert!(ring.memory().as_bytes() <= ring.ram_limit(budget), "{mode:?}");
        // The keyframe of the second GOP is in, so clips work again.
        assert_eq!(everything(&mut ring).start(), video_pts(GOP), "{mode:?}");
    }
}

#[test]
fn clear_drops_every_packet_but_keeps_its_blocks_and_counters() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_mib(4), TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(60_000, 12_000, 500);
        feeder.push(&mut ring, 10 * GOP + 5);
        let before = ring.stats();
        ring.clear();
        assert_eq!(ring.bytes(), ByteSize::ZERO, "{mode:?}");
        assert!(ring.snapshot(video_pts(0), feeder.newest(), feeder.newest()).is_err(), "{mode:?}");
        // The next generation waits for its keyframe and reuses the blocks.
        feeder.push(&mut ring, GOP - 5 + 2 * GOP);
        let after = ring.stats();
        let waited = u64::try_from(GOP - 5).unwrap();
        assert_eq!(
            after.dropped_before_keyframe,
            before.dropped_before_keyframe + waited,
            "{mode:?}"
        );
        assert_eq!(after.blocks_allocated, before.blocks_allocated, "{mode:?}");
        assert!(after.video_packets > before.video_packets, "{mode:?}");
        assert_eq!(everything(&mut ring).start(), video_pts(11 * GOP), "{mode:?}");
    }
}

/// The far end of every window in the stretch tests.
fn far() -> Timestamp {
    Timestamp::from_hns(i64::MAX)
}

/// The video and audio pts of a snapshot.
fn pts_of(snapshot: &Snapshot) -> (Vec<Timestamp>, Vec<Timestamp>) {
    let video = |p: &SnapshotPacket| matches!(p.kind, PacketKind::Video(_));
    let (v, a): (Vec<_>, Vec<_>) = snapshot.iter().partition(video);
    (v.iter().map(|p| p.pts).collect(), a.iter().map(|p| p.pts).collect())
}

/// Five GOPs, a park, a hole of three seconds, four GOPs from the resume at GOP 8.
fn two_stretches(mode: Mode, max_span: TimeSpan) -> (TestRing, Feeder) {
    let mut ring = TestRing::new(mode, ByteSize::from_gib(1), max_span);
    let mut feeder = Feeder::new(20_000, 4_000, 300);
    feeder.push(&mut ring, 5 * GOP);
    feeder.park_and_resume_at(&mut ring, 8 * GOP);
    feeder.push(&mut ring, 4 * GOP);
    (ring, feeder)
}

#[test]
fn a_window_reaching_back_over_a_park_starts_at_the_resume_and_holds_nothing_before_it() {
    for mode in MODES {
        let (mut ring, feeder) = two_stretches(mode, TimeSpan::from_secs(600));
        let resume = video_pts(8 * GOP);
        let now = feeder.newest();
        // The window starts in the hole, in the earlier stretch, before the ring.
        for start in [video_pts(6 * GOP), video_pts(2 * GOP + 10), Timestamp::from_hns(-1)] {
            let snapshot = ring.snapshot(start, now, now).unwrap();
            assert_eq!(snapshot.start(), resume, "{mode:?} from {start:?}");
            let first = snapshot.iter().next().unwrap();
            assert_eq!(first.kind, PacketKind::Video(FrameKind::Key), "{mode:?}");
            let (video, audio) = pts_of(&snapshot);
            assert_eq!(video.len(), usize::try_from(4 * GOP).unwrap(), "{mode:?}");
            assert!(!audio.is_empty(), "{mode:?}");
            // No packet from before the park, nor the resumed audio before the keyframe.
            assert!(video.iter().chain(&audio).all(|&pts| pts >= resume), "{mode:?}");
            assert_intact(&snapshot);
        }
    }
}

#[test]
fn a_window_anchored_in_an_earlier_stretch_ends_at_its_last_video_packet() {
    for mode in MODES {
        let (mut ring, feeder) = two_stretches(mode, TimeSpan::from_secs(600));
        let last = video_pts(5 * GOP - 1);
        let snapshot = ring.snapshot(video_pts(2 * GOP), feeder.newest(), video_pts(3 * GOP));
        let snapshot = snapshot.unwrap();
        assert_eq!(snapshot.start(), video_pts(2 * GOP), "{mode:?}");
        assert_eq!(snapshot.end(), last, "{mode:?}");
        let (video, audio) = pts_of(&snapshot);
        assert_eq!(video.len(), usize::try_from(3 * GOP).unwrap(), "{mode:?}");
        assert!(audio.iter().all(|&pts| pts <= last), "{mode:?}: no audio of the hole");
        assert_intact(&snapshot);

        // A start past the stretch's end still starts on that stretch's last keyframe.
        let late = ring.snapshot(video_pts(9 * GOP), far(), video_pts(GOP)).unwrap();
        assert_eq!((late.start(), late.end()), (video_pts(4 * GOP), last), "{mode:?}");
    }
}

#[test]
fn an_anchor_in_a_hole_takes_the_next_stretch_when_it_begins_inside_the_window() {
    for mode in MODES {
        let (mut ring, mut feeder) = two_stretches(mode, TimeSpan::from_secs(600));
        let (hole, resume) = (video_pts(6 * GOP), video_pts(8 * GOP));
        let window_end = video_pts(9 * GOP);
        let next = ring.snapshot(video_pts(5 * GOP), window_end, hole).unwrap();
        assert_eq!((next.start(), next.end()), (resume, window_end), "{mode:?}");
        let before = ring.snapshot(video_pts(5 * GOP), video_pts(7 * GOP), hole);
        assert!(before.is_err(), "{mode:?}: the window ends before the resume");

        // Parked: the newest stretch is closed, so an anchor after it finds nothing; the
        // stretches before it still clip.
        let last = feeder.newest();
        feeder.park_and_resume_at(&mut ring, 20 * GOP);
        let after = last + TimeSpan::from_secs(1);
        assert!(ring.snapshot(after, after + TimeSpan::from_secs(2), after).is_err(), "{mode:?}");
        let parked = ring.snapshot(video_pts(0), far(), video_pts(10 * GOP)).unwrap();
        assert_eq!((parked.start(), parked.end()), (resume, last), "{mode:?}");
        // The resume's keyframe begins the next stretch; the gap before it serves nothing.
        feeder.push(&mut ring, GOP);
        let gap = video_pts(20 * GOP) - TimeSpan::from_millis(200);
        let resumed = ring.snapshot(gap, far(), gap).unwrap();
        assert_eq!(resumed.start(), video_pts(20 * GOP), "{mode:?}");
    }
}

#[test]
fn a_resume_later_than_max_span_evicts_the_earlier_stretch() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(5));
        let mut feeder = Feeder::new(20_000, 4_000, 300);
        feeder.push(&mut ring, 4 * GOP);
        // A hole of two seconds: the earlier stretch stays as far as the span reaches back.
        feeder.park_and_resume_at(&mut ring, 6 * GOP);
        feeder.push(&mut ring, 1);
        let earlier = ring.snapshot(video_pts(0), far(), video_pts(2 * GOP)).unwrap();
        let kept = (video_pts(GOP), video_pts(4 * GOP - 1));
        assert_eq!((earlier.start(), earlier.end()), kept, "{mode:?}");
        // A hole of ten seconds: the resume's keyframe evicts every packet before it.
        feeder.push(&mut ring, GOP - 1);
        feeder.park_and_resume_at(&mut ring, 17 * GOP);
        feeder.push(&mut ring, 1);
        let snapshot = ring.snapshot(video_pts(0), far(), video_pts(GOP)).unwrap();
        let resume = video_pts(17 * GOP);
        assert_eq!(snapshot.start(), resume, "{mode:?}");
        let (video, audio) = pts_of(&snapshot);
        assert_eq!(video, [resume], "{mode:?}");
        assert!(audio.iter().all(|&pts| pts >= resume), "{mode:?}");
        assert_eq!(ring.span(), TimeSpan::ZERO, "{mode:?}");
        assert!(ring.stats().gops_evicted >= 5, "{mode:?}");
    }
}

#[test]
fn span_leaves_the_holes_out() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_gib(1), TimeSpan::from_secs(600));
        let mut feeder = Feeder::new(20_000, 4_000, 300);
        feeder.push(&mut ring, 3 * GOP);
        let first = video_pts(3 * GOP - 1).since(video_pts(0));
        assert_eq!(ring.span(), first, "{mode:?}");
        feeder.park_and_resume_at(&mut ring, 10 * GOP);
        assert_eq!(ring.span(), first, "{mode:?}: parked");
        feeder.push(&mut ring, 2 * GOP);
        let second = video_pts(12 * GOP - 1).since(video_pts(10 * GOP));
        assert_eq!(ring.span(), first + second, "{mode:?}");
    }
}

#[test]
fn clear_starts_a_first_stretch() {
    for mode in MODES {
        let (mut ring, mut feeder) = two_stretches(mode, TimeSpan::from_secs(600));
        // A generation while parked: the next keyframe begins the only stretch.
        ring.park();
        ring.clear();
        feeder.park_and_resume_at(&mut ring, 15 * GOP);
        feeder.push(&mut ring, 2 * GOP);
        let now = feeder.newest();
        let snapshot = ring.snapshot(video_pts(0), now, now).unwrap();
        assert_eq!(snapshot.start(), video_pts(15 * GOP), "{mode:?}");
        assert_eq!(ring.span(), now.since(video_pts(15 * GOP)), "{mode:?}");
        // Open again: an anchor past the newest packet is served, as before any park.
        let later = now + TimeSpan::from_secs(1);
        assert!(ring.snapshot(video_pts(16 * GOP), later, later).is_ok(), "{mode:?}");
    }
}

/// A packet of `kind` at `pts` with the bytes [`assert_intact`] expects.
fn push(ring: &mut TestRing, kind: PacketKind, pts: Timestamp, len: usize) {
    let mut buf = Vec::new();
    fill(kind, pts, len, &mut buf);
    match kind {
        PacketKind::Video(frame) => ring.push_video(pts, frame, &buf),
        PacketKind::Audio(track) => ring.push_audio(track, pts, &buf),
    }
    ring.settle();
}

/// The streams reach the ring at different times, so a block's bounds are each stream's own: the
/// sound of a clip's first and last frames may lie in the blocks before and after theirs.
#[test]
fn a_clip_holds_its_sound_from_the_blocks_around_its_frames() {
    let game = PacketKind::Audio(AudioTrackKind::Game);
    let microphone = PacketKind::Audio(AudioTrackKind::Microphone);
    let (key, delta) = (PacketKind::Video(FrameKind::Key), PacketKind::Video(FrameKind::Delta));
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_mib(64), TimeSpan::from_secs(600));
        // Two packets of this size never share a block, so every one lies in its own.
        let block = usize::try_from(ring.block_size().as_bytes()).unwrap() * 2 / 3;
        let at = |millis: i64| Timestamp::from_hns(millis * 10_000);
        push(&mut ring, key, at(0), block);
        push(&mut ring, game, at(900), block);
        // The sound of the keyframe at 1 s comes before it, the last frame's after the next one.
        push(&mut ring, game, at(1_010), block);
        push(&mut ring, key, at(1_000), block);
        push(&mut ring, delta, at(1_500), block);
        push(&mut ring, key, at(2_000), block);
        push(&mut ring, microphone, at(1_400), block);
        push(&mut ring, microphone, at(2_100), block);

        let clip = ring.snapshot(at(1_200), at(1_999), at(1_500)).unwrap();
        let packets: Vec<_> = clip.iter().map(|p| (p.kind, p.pts)).collect();
        let expected =
            [(key, at(1_000)), (game, at(1_010)), (microphone, at(1_400)), (delta, at(1_500))];
        assert_eq!(packets, expected, "{mode:?}");
        assert_eq!((clip.start(), clip.end()), (at(1_000), at(1_500)), "{mode:?}");
        assert_eq!((clip.packet_count(), clip.iter().len()), (4, 4), "{mode:?}");
        assert_eq!(clip.bytes().as_bytes(), u64::try_from(4 * block).unwrap(), "{mode:?}");
        assert_intact(&clip);
    }
}

/// A block's records count from its first packet in 32 bits: a packet minutes later, as after
/// a park, starts the next block and keeps its time.
#[test]
fn a_packet_minutes_after_its_block_began_keeps_its_time() {
    for mode in MODES {
        let mut ring = TestRing::new(mode, ByteSize::from_mib(64), TimeSpan::from_secs(3600));
        let key = PacketKind::Video(FrameKind::Key);
        let times = [0, 200, 220, 400, 1_000].map(|s| Timestamp::from_hns(s * HNS_PER_SEC));
        for at in times {
            push(&mut ring, key, at, 700);
        }
        let all = everything(&mut ring);
        assert_eq!(all.iter().map(|p| p.pts).collect::<Vec<_>>(), times, "{mode:?}");
        assert_intact(&all);
    }
}

/// Two clips over the same blocks: the ring evicts them, starts over with another format and is
/// parked, the clips are done in either order, and each keeps its own packets to its end.
#[test]
fn two_clips_of_the_same_blocks_keep_their_packets_whichever_ends_first() {
    for mode in MODES {
        for first_ends_first in [true, false] {
            let case = format!("{mode:?}, first ends first: {first_ends_first}");
            let budget = ByteSize::from_mib(8);
            let mut ring = TestRing::new(mode, budget, TimeSpan::from_secs(600));
            let mut feeder = Feeder::new(60_000, 12_000, 500);
            feeder.push(&mut ring, 4 * GOP + 30);
            let now = feeder.newest();
            let first = ring.snapshot(video_pts(GOP), video_pts(3 * GOP), now).unwrap();
            let second = ring.snapshot(video_pts(2 * GOP), now, now).unwrap();
            let window =
                |clip: &Snapshot| (clip.start(), clip.end(), clip.packet_count(), clip.bytes());
            let (before_first, before_second) = (window(&first), window(&second));

            // The ring wraps, the encoder changes its format, the game leaves the front.
            feeder.push(&mut ring, 20 * GOP);
            ring.clear();
            feeder.push(&mut ring, 6 * GOP);
            ring.park();
            assert_eq!(window(&first), before_first, "{case}");
            let (ends, stays, expected) = if first_ends_first {
                (first, second, before_second)
            } else {
                (second, first, before_first)
            };
            assert_intact(&ends);
            drop(ends);
            feeder.push(&mut ring, 20 * GOP);
            assert_eq!(window(&stays), expected, "{case}");
            assert_intact(&stays);
            drop(stays);
            feeder.push(&mut ring, 10 * GOP);
            assert!(ring.memory().as_bytes() <= ring.ram_limit(budget), "{case}");
            assert_intact(&everything(&mut ring));
        }
    }
}
