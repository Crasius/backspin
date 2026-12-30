//! Must-tests of SSD mode (`crate::spill`): the ring file in RAM, the spill worker on the test's
//! thread. A slow, stalled or failing drive and slots that snapshots hold cost RAM up to the
//! limit and then the oldest waiting groups of pictures, and what is left is whole.

use std::sync::atomic::Ordering;

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{Bitrate, ByteSize};

use crate::tests::{Feeder, GOP, Mode, TestRing, assert_intact, audio_pts, everything, video_pts};
use crate::{CutGap, PacketKind, Snapshot};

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
    let held = ring.ram_of_every_block();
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
    assert_eq!(late, Err(CutGap::Nothing));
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
