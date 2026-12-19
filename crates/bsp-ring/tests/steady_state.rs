//! RS-ENG-02: after warm-up, pushing packets and evicting whole GOPs allocates nothing, in memory
//! mode and in SSD mode with its hand-overs and completions. Its own test binary,
//! because it installs the counting allocator as the global allocator.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{HNS_PER_SEC, QpcClock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_ring::{FrameKind, ReplayRing, RingStats, SlotStore, SpillWorker, spill_slots};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const FPS: i64 = 144;
const BUDGET: ByteSize = ByteSize::from_mib(8);
const SSD_BLOCK: ByteSize = ByteSize::from_mib(1);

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
}

impl Rig {
    fn memory() -> Self {
        Self { ring: ReplayRing::new(BUDGET, TimeSpan::from_secs(120)), worker: None }
    }

    fn ssd() -> Self {
        let slots = spill_slots(BUDGET, SSD_BLOCK);
        let len = usize::try_from(SSD_BLOCK.as_bytes()).expect("a block fits usize");
        let store = (0..slots).map(|_| Mutex::new(vec![0_u8; len].into_boxed_slice())).collect();
        let store: Arc<dyn SlotStore> = Arc::new(PreallocatedStore(store));
        let (ring, worker) =
            ReplayRing::with_spill(BUDGET, TimeSpan::from_secs(120), store, SSD_BLOCK);
        Self { ring, worker: Some(worker) }
    }

    fn settle(&self) {
        if let Some(worker) = &self.worker {
            // A failed write is counted in the ring's stats, which the tests assert.
            while worker.try_step(&QpcClock, |_, _| {}) {}
        }
    }
}

/// 144 fps video with one-second GOPs and three audio tracks, as the encoders deliver it.
struct Stream {
    frame: i64,
    audio: i64,
    data: Vec<u8>,
}

impl Stream {
    fn new() -> Self {
        Self { frame: 0, audio: 0, data: vec![0x5a; 60_000] }
    }

    fn push_frame(&mut self, rig: &mut Rig) {
        let replay = &mut rig.ring;
        let pts = Timestamp::from_hns(self.frame * HNS_PER_SEC / FPS);
        let (kind, len) = if self.frame % FPS == 0 {
            (FrameKind::Key, 60_000)
        } else {
            (FrameKind::Delta, 9_000)
        };
        replay.push_video(pts, kind, self.data.get(..len).expect("the buffer holds a keyframe"));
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
    for (mode, mut rig) in [("memory", Rig::memory()), ("ssd", Rig::ssd())] {
        let mut stream = Stream::new();
        // Warm-up: the first fill allocates the blocks and grows the packet queues to their size.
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
    for (mode, mut rig) in [("memory", Rig::memory()), ("ssd", Rig::ssd())] {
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

/// The first fill of a ring as long as a match: 75 min of 240 fps video with one-second
/// GOPs and three audio tracks of 1024 samples a packet, with payloads so small that a push is
/// the index's work. One timed push at a time.
#[expect(
    clippy::disallowed_methods,
    reason = "the test thread times its own pushes: a measurement, no clock of the pipeline"
)]
fn fill_a_match(ring: &mut ReplayRing, seconds: i64) -> Duration {
    let (video, sound) = ([0x5a_u8; 64], [0x5a_u8; 16]);
    let mut longest = Duration::ZERO;
    let mut timed = |push: &mut dyn FnMut()| {
        let start = Instant::now();
        push();
        longest = longest.max(start.elapsed());
    };
    let mut packet = 0_i64;
    for frame in 0..seconds * 240 {
        let pts = Timestamp::from_hns(frame * HNS_PER_SEC / 240);
        let kind = if frame % 240 == 0 { FrameKind::Key } else { FrameKind::Delta };
        timed(&mut || ring.push_video(pts, kind, &video));
        loop {
            let apts = Timestamp::from_hns(packet * 1024 * HNS_PER_SEC / 48_000);
            if apts > pts {
                break;
            }
            for track in AudioTrackKind::ALL {
                timed(&mut || ring.push_audio(track, apts, &sound));
            }
            packet += 1;
        }
    }
    longest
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
    let (ring, worker) = ReplayRing::with_spill(ByteSize::from_gib(4), span, store, SSD_BLOCK);
    Rig { ring, worker: Some(worker) }
}

/// RS-ENG-02 for the index (`ring`, The index's room): a ring reserves its packet index for its
/// span when it is made and when it takes a longer one, so the first fill of a ring as long as
/// a match grows no queue inside a push. Five minutes of the first fill of a 20 min ring: an
/// index that grew by doubling would allocate three times for the video alone.
#[test]
fn the_first_fill_of_a_long_ring_allocates_nothing_after_warm_up() {
    let long = TimeSpan::from_secs(20 * 60);
    let mut resized = long_rig(TimeSpan::from_secs(60));
    drop(resized.ring.set_limits(ByteSize::from_gib(4), long));
    for (made, mut rig) in [("made long", long_rig(long)), ("made short", resized)] {
        let mut stream = Stream::new();
        // Warm-up: the head's block, the blocks being written and the pool.
        stream.push(&mut rig, 30 * FPS);
        let ((), allocations) = count_allocations(|| stream.push(&mut rig, 5 * 60 * FPS));
        let stats = rig.ring.stats();
        assert_eq!(allocations, 0, "{made}: allocations in five minutes of the first fill");
        assert_eq!(stats.gops_evicted + stats.budget_overflows, 0, "{made}: {stats:?}");
        assert!(rig.ring.span() > TimeSpan::from_secs(5 * 60), "{made}: {}", rig.ring.span());
    }
}

/// The numbers of rule `pipeline`, PL-07, for the index reserve: run it before and after a
/// change to the index and compare what it prints.
#[test]
#[ignore = "measure: fills a 75 min ring twice and prints the longest push and the allocations"]
fn measure_the_first_fill_of_a_match_long_ring() {
    for run in 0..2 {
        let mut ring = ReplayRing::new(ByteSize::from_mib(512), TimeSpan::from_secs(75 * 60));
        let (longest, allocations) = count_allocations(|| fill_a_match(&mut ring, 75 * 60));
        let RingStats { blocks_allocated, video_packets, audio_packets, .. } = ring.stats();
        println!("run {run}: longest push {longest:?}, allocations {allocations}");
        println!("  {blocks_allocated} blocks, {video_packets} video, {audio_packets} audio");
    }
}
