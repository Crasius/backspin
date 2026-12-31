//! RS-ENG-02: after warm-up, pushing packets and evicting whole GOPs allocates nothing, in memory
//! mode and in SSD mode with its hand-overs and completions. Its own test binary,
//! because it installs the counting allocator as the global allocator.

use std::io;
use std::sync::{Arc, Mutex};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, ManualClock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::{FrameKind, RamLimit, ReplayRing, SlotStore, SpillWorker, spill_slots};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const FPS: i64 = 144;
const BUDGET: ByteSize = ByteSize::from_mib(8);
const SSD_BLOCK: ByteSize = ByteSize::from_mib(1);
/// The RAM limit of the rings in SSD mode, as the engine sets it.
const RAM: ByteSize = ByteSize::from_mib(256);

/// A ring file in RAM whose slots are allocated up front, so a write allocates nothing.
struct PreallocatedStore(Vec<Mutex<Box<[u8]>>>);

impl SlotStore for PreallocatedStore {
    fn write(&self, slot: u32, bytes: &[u8]) -> io::Result<()> {
        let slot = self.0.get(usize::try_from(slot).map_err(io::Error::other)?);
        let slot = slot.ok_or_else(|| io::Error::other("no such slot"))?;
        let mut stored = slot.lock().map_err(|_| io::Error::other("a poisoned slot"))?;
        let dest = stored.get_mut(..bytes.len()).ok_or_else(|| io::Error::other("too long"))?;
        dest.copy_from_slice(bytes);
        Ok(())
    }

    fn read(&self, _slot: u32, _buf: &mut [u8]) -> io::Result<()> {
        Err(io::Error::other("the steady state reads nothing"))
    }
}

/// The ring under test; in SSD mode its spill worker writes every block handed to it after each
/// frame, on the test's thread, so the counting allocator sees its allocations too.
struct Rig {
    ring: ReplayRing,
    worker: Option<SpillWorker>,
    clock: ManualClock,
}

impl Rig {
    /// Rings the budget bounds.
    fn both() -> [(&'static str, Self); 2] {
        let span = TimeSpan::from_secs(120);
        [("memory", Self::memory(span)), ("ssd", Self::ssd(BUDGET, span, RAM))]
    }

    fn memory(span: TimeSpan) -> Self {
        let ring = ReplayRing::new(BUDGET, span);
        Self { ring, worker: None, clock: ManualClock::default() }
    }

    fn ssd(budget: ByteSize, span: TimeSpan, ram: ByteSize) -> Self {
        let slots = spill_slots(budget, SSD_BLOCK);
        let len = usize::try_from(SSD_BLOCK.as_bytes()).expect("a block fits usize");
        let store = (0..slots).map(|_| Mutex::new(vec![0_u8; len].into_boxed_slice())).collect();
        let store: Arc<dyn SlotStore> = Arc::new(PreallocatedStore(store));
        let (ring, worker) =
            ReplayRing::with_spill(budget, span, store, (SSD_BLOCK, RamLimit::new(ram)));
        Self { ring, worker: Some(worker), clock: ManualClock::default() }
    }

    fn settle(&self) {
        if let Some(worker) = &self.worker {
            // A failed write is counted in the ring's stats, which the tests assert.
            while worker.try_step(&self.clock, |_, _| {}) {}
        }
    }
}

/// 144 fps video with one-second GOPs and three audio tracks, as the encoders deliver it.
struct Stream {
    frame: i64,
    audio: i64,
    data: Vec<u8>,
    /// Its bitrate is divided by this.
    calm: usize,
}

impl Stream {
    fn new() -> Self {
        Self { frame: 0, audio: 0, data: vec![0x5a; 60_000], calm: 1 }
    }

    fn push_frame(&mut self, rig: &mut Rig) {
        let replay = &mut rig.ring;
        let pts = Timestamp::from_hns(self.frame * HNS_PER_SEC / FPS);
        let (kind, len) = if self.frame % FPS == 0 {
            (FrameKind::Key, 60_000)
        } else {
            (FrameKind::Delta, 9_000)
        };
        let data = self.data.get(..len / self.calm).expect("the buffer holds a keyframe");
        replay.push_video(pts, kind, data);
        loop {
            let apts = Timestamp::from_hns(self.audio * 1024 * HNS_PER_SEC / 48_000);
            if apts > pts {
                break;
            }
            for track in AudioTrackKind::ALL {
                replay.push_audio(track, apts, self.data.get(..420).expect("the buffer is larger"));
            }
            self.audio += 1;
        }
        self.frame += 1;
        rig.settle();
    }

    fn push(&mut self, rig: &mut Rig, frames: i64) {
        for _ in 0..frames {
            self.push_frame(rig);
        }
    }
}

#[test]
fn pushing_and_evicting_allocate_nothing_after_warm_up() {
    for (mode, mut rig) in Rig::both() {
        let mut stream = Stream::new();
        // Warm-up: the first fill allocates the blocks and the chunks of their records.
        stream.push(&mut rig, 30 * FPS);
        let before = rig.ring.stats();
        let ((), allocations) = count_allocations(|| stream.push(&mut rig, 10_000));
        let after = rig.ring.stats();
        assert_eq!(allocations, 0, "{mode}: allocations in 10,000 frames with their audio");
        assert!(after.gops_evicted >= before.gops_evicted + 60, "{mode}: {after:?}");
        assert_eq!(after.blocks_allocated, before.blocks_allocated, "{mode}");
        if rig.worker.is_some() {
            // 69 s of 1.4 MB/s in 1 MiB blocks: about 93 of them.
            assert!(after.blocks_spilled > before.blocks_spilled + 80, "{mode}: {after:?}");
            assert_eq!(after.blocks_kept_in_ram + after.spill_failures, 0, "{mode}: {after:?}");
        }
    }
}

#[test]
fn the_steady_state_is_allocation_free_again_after_a_snapshot() {
    for (mode, mut rig) in Rig::both() {
        let mut stream = Stream::new();
        stream.push(&mut rig, 30 * FPS);
        let end = Timestamp::from_hns((stream.frame - 1) * HNS_PER_SEC / FPS);
        let snapshot = rig.ring.snapshot(end - TimeSpan::from_secs(2), end, end);
        let snapshot = snapshot.expect("two seconds are in");
        // While the snapshot holds blocks the ring allocates replacements; once it is gone the
        // steady state is allocation-free again.
        stream.push(&mut rig, 10 * FPS);
        assert!(rig.ring.stats().blocks_held_by_snapshots > 0, "{mode}");
        drop(snapshot);
        stream.push(&mut rig, 10 * FPS);
        let ((), allocations) = count_allocations(|| stream.push(&mut rig, 10_000));
        assert_eq!(allocations, 0, "{mode}");
    }
}

/// Regression: the chunks of records a clip still reads do not come back to the ring, and a push
/// allocated one for each the ring passed meanwhile. The cut brings them. A block costs its buffer
/// and the count of its holders, two allocations.
#[test]
fn what_a_clip_holds_while_the_ring_passes_it_costs_blocks_and_nothing_else() {
    for (mode, mut rig) in Rig::both() {
        let mut stream = Stream::new();
        stream.push(&mut rig, 60 * FPS);
        for clip in 0..3 {
            let end = Timestamp::from_hns((stream.frame - 1) * HNS_PER_SEC / FPS);
            let clip_of_all = rig.ring.snapshot(Timestamp::default(), end, end);
            let clip_of_all = clip_of_all.expect("the whole ring");
            let before = rig.ring.stats();
            let ((), allocations) = count_allocations(|| stream.push(&mut rig, 20 * FPS));
            let after = rig.ring.stats();
            let blocks = after.blocks_allocated - before.blocks_allocated;
            assert!(after.packets_evicted > before.packets_evicted + 4 * 1024, "{mode}: {after:?}");
            assert_eq!(allocations, 2 * blocks, "{mode}: clip {clip}, {blocks} blocks");
            drop(clip_of_all);
            stream.push(&mut rig, 20 * FPS);
        }
    }
}

/// Regression: a block of a calm picture holds many times the packets of the one before it, whose
/// list of records it took over: the list grew, and moved, inside a push.
#[test]
fn a_bitrate_that_falls_and_rises_again_allocates_nothing() {
    let span = TimeSpan::from_secs(4);
    for (mode, mut rig) in [("memory", Rig::memory(span)), ("ssd", Rig::ssd(BUDGET, span, RAM))] {
        let mut stream = Stream::new();
        // The first calm picture holds more packets than any before it, up to a block's more.
        for calm in [1, 40] {
            stream.calm = calm;
            stream.push(&mut rig, 60 * FPS);
        }
        for calm in [1, 40, 1] {
            stream.calm = calm;
            let ((), allocations) = count_allocations(|| stream.push(&mut rig, 60 * FPS));
            assert_eq!(allocations, 0, "{mode}, a bitrate divided by {calm}");
        }
        assert_eq!(rig.ring.stats().budget_overflows, 0, "{mode}: the span bounds it");
    }
}

/// Regression: the blocks given up while a drive stood still left their numbers behind, in the
/// ring's order and behind a block that a clip held in the queue for the drive. Both lists grew
/// inside a push, and the drive's return went through all of them in one.
#[test]
fn a_drive_that_stands_still_and_comes_back_allocates_nothing() {
    let mib = ByteSize::from_mib;
    let mut rig = Rig::ssd(mib(64), TimeSpan::from_secs(120), mib(16));
    let mut stream = Stream::new();
    stream.push(&mut rig, 60 * FPS);
    let worker = rig.worker.take();
    // The queue for the drive fills, and a clip reads the block that waits first behind it.
    stream.push(&mut rig, 6 * FPS);
    let now = Timestamp::from_hns((stream.frame - 1) * HNS_PER_SEC / FPS);
    let clip = rig.ring.snapshot(now, now, now).expect("the newest second is in");
    // The ring reaches back as far as it may, and the records of the packets it lost with it.
    stream.push(&mut rig, 140 * FPS);
    assert!(rig.ring.stats().blocks_given_up > 0, "{:?}", rig.ring.stats());
    let ((), allocations) = count_allocations(|| stream.push(&mut rig, 120 * FPS));
    assert_eq!(allocations, 0, "while it stands still");
    drop(clip);
    // The room the clip leaves takes new blocks.
    stream.push(&mut rig, 5 * FPS);
    rig.worker = worker;
    let given_up = rig.ring.stats().blocks_given_up;
    let ((), allocations) = count_allocations(|| stream.push(&mut rig, 30 * FPS));
    assert_eq!(allocations, 0, "once it is back");
    assert_eq!(rig.ring.stats().blocks_given_up, given_up, "{:?}", rig.ring.stats());
}

/// A ring file that keeps nothing: a ring too long to hold in a test's RAM spills into it.
struct Discarding;

impl SlotStore for Discarding {
    fn write(&self, _slot: u32, _bytes: &[u8]) -> io::Result<()> {
        Ok(())
    }

    fn read(&self, _slot: u32, _buf: &mut [u8]) -> io::Result<()> {
        Err(io::Error::other("the first fill reads nothing"))
    }
}

/// A ring in SSD mode with room for 20 min of the stream, made with `span`.
fn long_rig(span: TimeSpan) -> Rig {
    let store: Arc<dyn SlotStore> = Arc::new(Discarding);
    let (ring, worker) =
        ReplayRing::with_spill(ByteSize::from_gib(4), span, store, (SSD_BLOCK, RamLimit::new(RAM)));
    Rig { ring, worker: Some(worker), clock: ManualClock::default() }
}

/// The first fill of a ring as long as a match: a push takes a chunk for the records now and then,
/// two allocations and less than one a block, and nothing else grows. Five minutes of the first
/// fill of a 20 min ring, made with its span or given it later: queues of the packets would double
/// inside a push and copy what they hold.
#[test]
fn the_first_fill_of_a_long_ring_allocates_chunks_of_records_only() {
    let long = TimeSpan::from_secs(20 * 60);
    let mut resized = long_rig(TimeSpan::from_secs(60));
    drop(resized.ring.set_limits(ByteSize::from_gib(4), long));
    for (made, mut rig) in [("made long", long_rig(long)), ("made short", resized)] {
        let mut stream = Stream::new();
        // Warm-up: the head's block, the blocks being written and the pool.
        stream.push(&mut rig, 30 * FPS);
        let before = rig.ring.stats();
        let ((), allocations) = count_allocations(|| stream.push(&mut rig, 5 * 60 * FPS));
        let stats = rig.ring.stats();
        // Every block the pushes opened, but the head, went to the drive.
        let opened = stats.blocks_spilled - before.blocks_spilled + 1;
        assert!(allocations < opened, "{made}: {allocations} for {opened} blocks");
        assert_eq!(stats.blocks_allocated, before.blocks_allocated, "{made}: the pool serves all");
        assert_eq!(stats.gops_evicted + stats.budget_overflows, 0, "{made}: {stats:?}");
        assert!(rig.ring.span() > TimeSpan::from_secs(5 * 60), "{made}: {}", rig.ring.span());
    }
}
