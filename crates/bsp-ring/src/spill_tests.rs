//! Must-tests of SSD mode (`crate::spill`): the ring file in RAM, the spill worker on the test's
//! thread. A slow, stalled or failing drive and slots that snapshots hold cost RAM up to the
//! limit and then the oldest waiting groups of pictures, and what is left is whole.

use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};

use crate::tests::{
    Feeder, GOP, Mode, TestRing, assert_intact, audio_pts, everything, ram_of, video_pts,
};
use crate::{CutGap, PacketKind, RamLimit, SlotStore, Snapshot, SpillWorker};

/// A 20 s budget of a 100 Mbit/s stream: 250 MB in blocks of 3.9 MB.
fn owner_like() -> (TestRing, Feeder, ByteSize) {
    let bitrate = Bitrate::from_mbps(100);
    let budget = bitrate.bytes_over(TimeSpan::from_secs(20));
    let ring = TestRing::new(Mode::Ssd, budget, TimeSpan::from_secs(120));
    (ring, Feeder::at_bitrate(bitrate), budget)
}

#[test]
fn closed_blocks_leave_ram_for_slots_that_are_reused() {
    let (mut ring, mut feeder, budget) = owner_like();
    let limit = ring.ram_limit(budget);
    let mut peak = 0;
    // Three budgets' worth, so every slot is written about three times.
    for _ in 0..60 * GOP {
        feeder.push_frame(&mut ring);
        peak = peak.max(ring.memory().as_bytes());
    }
    assert!(peak <= limit, "peak {peak} above {limit}");
    let stats = ring.stats();
    let slots = budget.as_bytes().div_ceil(ring.block_size().as_bytes());
    assert!(stats.blocks_spilled > 2 * slots, "{stats:?}");
    assert_eq!(stats.blocks_kept_in_ram + stats.spill_failures, 0, "{stats:?}");
    // About 19 s of the 20 s budget: the disk holds what RAM no longer does.
    assert!(ring.span() > TimeSpan::from_secs(15), "{}", ring.span());
    assert_intact(&everything(&mut ring));
}

#[test]
fn a_snapshot_holds_its_disk_slots_until_it_is_dropped() {
    let (mut ring, mut feeder, budget) = owner_like();
    feeder.push(&mut ring, 25 * GOP);
    // The oldest second: blocks on the disk only.
    let oldest = ring.snapshot(video_pts(0), feeder.newest(), feeder.newest()).unwrap();
    let start = oldest.start();
    let clip = ring
        .snapshot(start, start + TimeSpan::from_secs(1), start + TimeSpan::from_secs(1))
        .unwrap();
    drop(oldest);

    // Twice the budget: the ring evicts the clip's blocks and fills the file around its slots.
    feeder.push(&mut ring, 40 * GOP);
    assert!(
        ring.snapshot(start, start + TimeSpan::from_secs(1), start + TimeSpan::from_secs(1))
            .is_err(),
        "evicted"
    );
    let stats = ring.stats();
    assert_eq!(stats.slots_exhausted, 0, "spare slots cover a short clip: {stats:?}");
    assert_intact(&clip);

    // A snapshot of the whole ring holds every slot: new blocks wait in RAM, up to the limit.
    let all = everything(&mut ring);
    for _ in 0..10 * GOP {
        feeder.push_frame(&mut ring);
        at_most_the_limit(&ring);
    }
    let stats = ring.stats();
    assert!(stats.slots_exhausted > 0, "{stats:?}");
    assert_intact(&all);
    assert_intact(&clip);

    // Its slots come back: the blocks spill again and RAM falls to the head and a few blocks.
    drop(all);
    drop(clip);
    let spilled = ring.stats().blocks_spilled;
    feeder.push(&mut ring, 25 * GOP);
    assert!(ring.stats().blocks_spilled > spilled);
    assert!(ring.memory().as_bytes() <= ring.ram_limit(budget), "{}", ring.memory());
    assert_intact(&everything(&mut ring));
}

/// The most RAM the tests' rings may hold, whatever the drive does.
fn at_most_the_limit(ring: &TestRing) {
    let held = ring.limit.held();
    assert!(held <= ring.ram, "{held} of {}", ring.ram);
}

/// Every packet of a clip is there: whole seconds of frames and of each track from its keyframe
/// to its last frame.
fn assert_whole(clip: &Snapshot) {
    let frame_at = |from: i64, at| (from..from + 200 * GOP).find(|frame| video_pts(*frame) >= at);
    let first = frame_at(0, clip.start()).unwrap();
    assert!(video_pts(first) == clip.start() && first % GOP == 0, "it starts on a keyframe");
    let last = frame_at(first, clip.end()).unwrap();
    let frames: Vec<_> = clip
        .iter()
        .filter(|packet| matches!(packet.kind, PacketKind::Video(_)))
        .map(|packet| packet.pts)
        .collect();
    let to = frames.last().copied().unwrap();
    let expected: Vec<_> = (first..=last).map(video_pts).filter(|pts| *pts <= to).collect();
    assert_eq!(frames, expected, "every frame from its keyframe on");
    for track in AudioTrackKind::ALL {
        let sound: Vec<_> = clip
            .iter()
            .filter(|packet| packet.kind == PacketKind::Audio(track))
            .map(|packet| packet.pts)
            .collect();
        let expected: Vec<_> = (0..)
            .map(audio_pts)
            .skip_while(|pts| *pts < clip.start())
            .take_while(|pts| *pts <= clip.end())
            .collect();
        assert_eq!(sound, expected, "{track:?} without a gap");
    }
    assert_intact(clip);
}

/// The clips of every stretch the ring holds, found by going through it second by second.
fn stretches(ring: &mut TestRing, seconds: i64) -> Vec<Snapshot> {
    let far = Timestamp::from_hns(i64::MAX);
    let mut found: Vec<Snapshot> = Vec::new();
    for second in 0..seconds {
        let at = video_pts(second * GOP);
        if found.last().is_some_and(|clip| clip.end() >= at) {
            continue;
        }
        if let Ok(clip) = ring.snapshot(at, far, at)
            && found.last().is_none_or(|before| before.start() < clip.start())
        {
            found.push(clip);
        }
    }
    found
}

#[test]
fn a_stalled_drive_costs_the_oldest_waiting_groups_and_never_more_ram_than_the_limit() {
    let (mut ring, mut feeder, _) = owner_like();
    feeder.push(&mut ring, 5 * GOP);
    ring.stalled = true;
    let stalled = TimeSpan::from_secs(14);
    for _ in 0..14 * GOP {
        feeder.push_frame(&mut ring);
        at_most_the_limit(&ring);
    }
    let stats = ring.stats();
    assert!(stats.blocks_given_up > 0 && stats.packets_given_up > 0, "{stats:?}");
    // What came while the drive stood and has no room in RAM, in whole groups of pictures.
    let lost = ring.given_up();
    let room = TimeSpan::from_millis(i64::try_from(ring.ram.as_bytes() / 12_500).unwrap());
    let least = stalled - room;
    assert!(lost > least && lost < least + TimeSpan::from_millis(2_500), "{lost}, not {least}");
    let held = ring.span();

    // The newest seconds are there, whole.
    let now = feeder.newest();
    let clip = ring.snapshot(now - TimeSpan::from_secs(2), now, now).unwrap();
    assert_eq!(clip.end(), now);
    assert_whole(&clip);
    drop(clip);

    // The drive catches up: nothing more is lost, everything reads back, RAM falls again.
    ring.stalled = false;
    feeder.push(&mut ring, 4 * GOP);
    assert_eq!(ring.stats().packets_given_up, stats.packets_given_up);
    assert_eq!(ring.given_up(), lost);
    assert!(ring.span() > held + TimeSpan::from_secs(3), "{}", ring.span());
    assert!(ring.memory().as_bytes() <= ring.ram_limit(ring.ram), "{}", ring.memory());
    let clips = stretches(&mut ring, 23);
    assert!(clips.len() >= 2, "a stretch before the hole and one after it");
    clips.iter().for_each(assert_whole);
    drop(clips);

    // The hole leaves with the footage around it, and so does what the ring says of it.
    feeder.push(&mut ring, 40 * GOP);
    assert_eq!(ring.given_up(), TimeSpan::ZERO);
}

/// The moment of a clip lies in the hole: it shows the way up to it and never the footage after
/// it, which is another moment's.
#[test]
fn a_clip_of_a_lost_moment_ends_before_it() {
    let (mut ring, mut feeder, _) = owner_like();
    feeder.push(&mut ring, 5 * GOP);
    ring.stalled = true;
    feeder.push(&mut ring, 14 * GOP);
    let whole = stretches(&mut ring, 19);
    let [before, after]: [Snapshot; 2] = whole.try_into().expect("one hole");
    let (hole, resumed) = (before.end(), after.start());
    // The two hold most of the limit, and a third clip would find no room.
    drop((before, after));
    let moment = hole + TimeSpan::from_millis(500);
    assert!(moment < resumed);
    let (start, end) = (moment - TimeSpan::from_secs(2), resumed + TimeSpan::from_secs(1));
    let clip = ring.snapshot(start, end, moment).unwrap();
    assert!(clip.start() <= start);
    assert_eq!(clip.end(), hole);
    assert_whole(&clip);
    // Nothing of its window is left before the hole: there is no such clip.
    let late = ring.snapshot(moment, end, moment).map(drop);
    assert_eq!(late, Err(CutGap::GivenUp));
}

/// Regression: once the footage before a hole had left the ring, a clip of a moment in the hole
/// showed the footage after it, and nothing said that anything was missing.
#[test]
fn a_lost_moment_stays_lost_when_the_footage_before_it_has_left() {
    let (mut ring, mut feeder, _) = owner_like();
    feeder.push(&mut ring, 5 * GOP);
    ring.stalled = true;
    feeder.push(&mut ring, 14 * GOP);
    let whole = stretches(&mut ring, 19);
    let [before, after]: [Snapshot; 2] = whole.try_into().expect("one hole");
    let hole = before.end();
    drop((before, after));
    let lost = ring.given_up();
    ring.stalled = false;
    let part = TimeSpan::from_millis(500);
    while ring.snapshot(hole - part, hole, hole - part).is_ok() {
        feeder.push_frame(&mut ring);
    }
    let (moment, second) = (hole + part, TimeSpan::from_secs(1));
    let now = feeder.newest();
    let resumed = ring.snapshot(moment, now, now).unwrap().start();
    assert!(moment < resumed);
    let clip = ring.snapshot(moment - second, resumed + second, moment).map(drop);
    assert_eq!(clip, Err(CutGap::GivenUp));
    assert_eq!(ring.given_up(), lost, "the hole is still what the oldest footage follows");
    let own = ring.snapshot(moment, resumed + part, resumed + part).unwrap();
    assert_eq!(own.start(), resumed, "a moment after the hole is there");
    drop(own);
    while ring.snapshot(resumed, resumed, resumed).is_ok() {
        feeder.push_frame(&mut ring);
    }
    assert_eq!(ring.given_up(), TimeSpan::ZERO);
}

/// Two clips are saved while the drive stalls: the ring cannot free what they read, so it gives
/// up around them, a third that would leave it too little is refused, and all of it ends once
/// the clips are done and the drive writes again.
#[test]
fn clips_at_the_limit_stay_whole_and_a_clip_too_many_is_refused() {
    let (mut ring, mut feeder, _) = owner_like();
    feeder.push(&mut ring, 3 * GOP);
    ring.stalled = true;
    feeder.push(&mut ring, 2 * GOP);
    let now = feeder.newest();
    let first = ring.snapshot(now - TimeSpan::from_millis(900), now, now).unwrap();
    feeder.push(&mut ring, GOP);
    let now = feeder.newest();
    let second = ring.snapshot(now - TimeSpan::from_millis(900), now, now).unwrap();
    let mut refused = Vec::new();
    let mut held = Vec::new();
    // Six clips a second for eight seconds: each closes the block being filled.
    for _ in 0..6 * 8 {
        for _ in 0..GOP / 6 {
            feeder.push_frame(&mut ring);
            at_most_the_limit(&ring);
        }
        let now = feeder.newest();
        match ring.snapshot(now - TimeSpan::from_millis(900), now, now) {
            Ok(clip) => held.push(clip),
            Err(gap) => refused.push(gap),
        }
    }
    // Around the clips the ring keeps less than a second, so later ones may find nothing at all.
    assert_eq!(refused.first(), Some(&CutGap::NoRam), "the clips fill the limit");
    let of_ram = refused.iter().filter(|gap| **gap == CutGap::NoRam).count();
    assert_eq!(ring.stats().cuts_refused, u64::try_from(of_ram).unwrap());
    [&first, &second].into_iter().chain(&held).for_each(assert_whole);

    // The first clip ends first; the second keeps its blocks.
    drop(first);
    feeder.push(&mut ring, GOP);
    assert_whole(&second);
    drop((second, held));
    ring.stalled = false;
    feeder.push(&mut ring, 4 * GOP);
    let lost = ring.stats().packets_given_up;
    feeder.push(&mut ring, 10 * GOP);
    assert_eq!(ring.stats().packets_given_up, lost, "it lives again");
    let now = feeder.newest();
    assert_whole(&ring.snapshot(now - TimeSpan::from_secs(3), now, now).unwrap());
    assert!(ring.memory().as_bytes() <= ring.ram_limit(ring.ram), "{}", ring.memory());
}

/// A write that failed is tried again in another slot, at most once per block that closes.
#[test]
fn a_failed_write_is_tried_again_in_another_slot_and_no_more_than_once_a_block() {
    let (mut ring, mut feeder, _) = owner_like();
    feeder.push(&mut ring, 5 * GOP);
    let store = ring.store.clone().unwrap();
    let spilled = ring.stats().blocks_spilled;
    store.failing.store(true, Ordering::Relaxed);
    feeder.push(&mut ring, 3 * GOP);
    let failed = store.failed.lock().unwrap().clone();
    // 37 MB in blocks of 3.9 MB.
    assert!(failed.len() >= 10 && failed.len() <= 2 * 11, "{failed:?}");
    assert!(failed.windows(2).all(|pair| pair[0] != pair[1]), "{failed:?}");
    assert_eq!(ring.stats().blocks_spilled, spilled);
    store.failing.store(false, Ordering::Relaxed);
    feeder.push(&mut ring, 5 * GOP);
    // Every block but the head and those just handed over is on the drive, the failed ones too.
    let stats = ring.stats();
    assert_eq!(stats.packets_given_up, 0, "{stats:?}");
    assert!(stats.blocks_spilled - spilled >= 24, "{stats:?}");
    assert!(ring.memory().as_bytes() <= ring.ram_limit(ring.ram), "{}", ring.memory());
    assert_whole(&everything(&mut ring));
}

/// Packets larger than a block fit no slot and count too.
#[test]
fn packets_larger_than_a_block_stay_within_the_limit() {
    let (mut ring, _, _) = owner_like();
    let block = usize::try_from(ring.block_size().as_bytes()).unwrap();
    let mut feeder = Feeder::new(block + 1_000, 20_000, 400);
    for _ in 0..30 * GOP {
        feeder.push_frame(&mut ring);
        at_most_the_limit(&ring);
    }
    let stats = ring.stats();
    assert!(stats.jumbo_blocks == 30 && stats.blocks_given_up > 0, "{stats:?}");
    let now = feeder.newest();
    assert_whole(&ring.snapshot(now - TimeSpan::from_secs(5), now, now).unwrap());
}

/// Regression: every block that waited was given up for a keyframe that needs a block of its own,
/// since their RAM went to the pool, which such a block does not take from; the keyframe was lost
/// as well.
#[test]
fn a_keyframe_larger_than_a_block_costs_no_more_than_its_room() {
    let (mut ring, mut feeder, _) = owner_like();
    ring.stalled = true;
    feeder.push(&mut ring, 9 * GOP);
    let before = ring.stats();
    assert!(before.blocks_given_up > 0, "at the limit: {before:?}");
    let block = usize::try_from(ring.block_size().as_bytes()).unwrap();
    let key_len = std::mem::replace(&mut feeder.key_len, block + block / 4);
    feeder.push_frame(&mut ring);
    at_most_the_limit(&ring);
    let stats = ring.stats();
    assert_eq!(stats.jumbo_blocks, 1);
    let cost = stats.blocks_given_up - before.blocks_given_up;
    assert!(cost <= 4, "one group of pictures makes room for it, not {cost} blocks");
    let now = feeder.newest();
    let clip = ring.snapshot(now - TimeSpan::from_millis(500), now, now).unwrap();
    assert_eq!(clip.end(), now);
    assert_whole(&clip);

    // One that finds no room whatever is given up costs itself and nothing else.
    feeder.push(&mut ring, GOP - 1);
    feeder.key_len = 21 * block;
    let before = ring.stats();
    feeder.push_frame(&mut ring);
    let stats = ring.stats();
    assert_eq!(stats.blocks_given_up, before.blocks_given_up);
    assert_eq!(stats.packets_given_up, before.packets_given_up + 1);
    feeder.key_len = key_len;
    feeder.push(&mut ring, 2 * GOP - 1);
    let now = feeder.newest();
    assert_whole(&ring.snapshot(now, now, now).unwrap());
}

/// A ring whose blocks hold one group of pictures each, and its feeder.
const SMALL: ByteSize = ByteSize::from_mib(64);
const SPAN: TimeSpan = TimeSpan::from_secs(120);

fn a_group_a_block() -> Feeder {
    Feeder::new(100_000, 6_000, 400)
}

/// Whether the ring's limit has no room for another block.
fn is_full(ring: &TestRing) -> bool {
    ring.limit.held().as_bytes() + ring.block_size().as_bytes() > ring.ram.as_bytes()
}

/// A ring file whose writes hang until the test lets them go.
#[derive(Default)]
struct Hanging {
    /// The writes that began, and whether they may end.
    state: Mutex<(u32, bool)>,
    changed: Condvar,
}

impl Hanging {
    fn await_write(&self) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let began = self.changed.wait_while(state, |(began, _)| *began == 0);
        drop(began.unwrap_or_else(PoisonError::into_inner));
    }

    /// For the test's end, however it ends.
    fn let_go_at_the_end(&self) -> LetGo<'_> {
        LetGo(self)
    }
}

struct LetGo<'a>(&'a Hanging);

impl Drop for LetGo<'_> {
    fn drop(&mut self) {
        let Self(store) = self;
        store.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        store.changed.notify_all();
    }
}

impl SlotStore for Hanging {
    fn write(&self, _slot: u32, _bytes: &[u8]) -> io::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0 += 1;
        self.changed.notify_all();
        let done = self.changed.wait_while(state, |(_, may_end)| !*may_end);
        drop(done.unwrap_or_else(PoisonError::into_inner));
        Ok(())
    }

    fn read(&self, _slot: u32, _buf: &mut [u8]) -> io::Result<()> {
        Err(io::Error::other("nothing here is read"))
    }
}

/// Regression: a clip of every block that waited was let in while one write hung and four stood
/// behind it. The block being filled had counted as free and as one to go on with, so no block
/// was left for the next group of pictures.
#[test]
fn a_clip_leaves_the_ring_blocks_to_go_on_with_while_a_write_hangs() {
    let store = Arc::new(Hanging::default());
    let limit = RamLimit::new(ram_of(SMALL));
    std::thread::scope(|scope| {
        let _end = store.let_go_at_the_end();
        let (mut ring, worker) = TestRing::over(store.clone(), (SMALL, SPAN), &limit);
        scope.spawn(move || worker.run(&ManualClock::default(), |_, _| {}));
        let mut feeder = a_group_a_block();
        feeder.push(&mut ring, GOP + 1);
        store.await_write();
        feeder.push(&mut ring, 23 * GOP - 1);
        assert!(is_full(&ring), "24 blocks are in RAM");
        // The first five are the drive's, the last one is being filled.
        let clip_of = |ring: &mut TestRing, groups: std::ops::Range<i64>| {
            let (from, to) = (video_pts(groups.start * GOP), video_pts(groups.end * GOP - 1));
            ring.snapshot(from, to, from)
        };
        let all = clip_of(&mut ring, 5..23).map(drop);
        assert_eq!(all, Err(CutGap::NoRam));
        let clip = clip_of(&mut ring, 5..17).unwrap();
        for _ in 0..4 * GOP {
            feeder.push_frame(&mut ring);
            at_most_the_limit(&ring);
        }
        assert_eq!(ring.stats().dropped_before_keyframe, 0, "every group found its block");
        assert_whole(&clip);
        drop(clip);
        let now = feeder.newest();
        assert_whole(&ring.snapshot(now, now, now).unwrap());
    });
}

/// Regression: back at the first of two programs, the second gave up all but its newest blocks for
/// the half the first one had already.
#[test]
fn of_two_programs_in_turn_neither_takes_the_others_half() {
    let limit = RamLimit::new(ram_of(SMALL));
    let ring = || -> (TestRing, SpillWorker) {
        TestRing::over(Arc::new(Hanging::default()), (SMALL, SPAN), &limit)
    };
    let ((mut first, _first_worker), (mut second, _second_worker)) = (ring(), ring());
    a_group_a_block().push(&mut first, 30 * GOP);
    first.park();
    first.make_way(second.owned().unwrap());
    let mut feeder = a_group_a_block();
    feeder.push(&mut second, 30 * GOP);
    second.park();

    let (kept, old) = (second.span(), feeder.newest() - TimeSpan::from_secs(6));
    let owned = first.owned().unwrap();
    second.make_way(owned);
    assert_eq!(second.span(), kept);
    assert_whole(&second.snapshot(old, old + TimeSpan::from_secs(1), old).unwrap());
    // One that holds nothing yet gets its half.
    second.make_way(ByteSize::ZERO);
    assert!(second.span() < kept);
}

/// Regression: each ring had the whole limit for itself, so a parked game, a new one and a writer
/// left in a hanging write took three times as much.
#[test]
fn the_rings_of_one_drive_share_the_limit_and_the_running_one_gets_half() {
    let limit = RamLimit::new(ram_of(SMALL));
    let ring = || -> (TestRing, SpillWorker) {
        TestRing::over(Arc::new(Hanging::default()), (SMALL, SPAN), &limit)
    };
    let (mut gone, left_behind) = ring();
    a_group_a_block().push(&mut gone, 6 * GOP);
    drop(gone);
    let (mut parked, _parked_worker) = ring();
    let mut feeder = a_group_a_block();
    for _ in 0..30 * GOP {
        feeder.push_frame(&mut parked);
        at_most_the_limit(&parked);
    }
    assert!(is_full(&parked));
    parked.park();
    let (parked_at, second) = (feeder.newest(), TimeSpan::from_secs(1));

    let (mut running, _running_worker) = ring();
    parked.make_way(running.owned().unwrap());
    let mut feeder = a_group_a_block();
    for _ in 0..30 * GOP {
        feeder.push_frame(&mut running);
        at_most_the_limit(&running);
    }
    let stats = running.stats();
    assert_eq!(stats.dropped_before_keyframe, 0, "{stats:?}");
    assert!(running.span() >= TimeSpan::from_secs(7), "{}", running.span());
    let now = feeder.newest();
    assert_whole(&running.snapshot(now, now, now).unwrap());
    // What it is held to is not taken from the parked one, whose newest seconds are there.
    assert_whole(&parked.snapshot(parked_at - second, parked_at, parked_at).unwrap());
    let held = limit.held();
    drop(left_behind);
    assert!(limit.held() < held, "the writer's blocks counted until now");
}
