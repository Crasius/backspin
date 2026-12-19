//! Must-tests of SSD mode (`crate::spill`): the ring file in RAM, the spill worker on the
//! test's thread. No packet is ever lost to the disk: a slow, stalled or failing write, or a
//! file whose slots snapshots hold, keeps the block in RAM within the budget.

use std::sync::atomic::Ordering;

use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, ByteSize};

use crate::SPILL_QUEUE;
use crate::tests::{Feeder, GOP, Mode, TestRing, assert_intact, everything, heap, video_pts};

/// A 20 s budget of a 100 Mbit/s stream: 250 MB in blocks of 3.9 MB.
fn owner_like() -> (TestRing, Feeder, ByteSize) {
    let bitrate = Bitrate::from_mbps(100);
    let budget = bitrate.bytes_over(TimeSpan::from_secs(20));
    let ring = TestRing::new(Mode::Ssd, budget, TimeSpan::from_secs(120));
    (ring, Feeder::at_bitrate(bitrate), budget)
}

/// The most RAM an SSD ring may hold while its disk takes nothing: memory mode's budget plus
/// one block, plus the blocks queued for or under a write, each with its alignment padding
/// (`crate::spill`, Overflow).
fn overflow_limit(ring: &TestRing, budget: ByteSize) -> u64 {
    let block = ring.block_size().as_bytes();
    let in_use = budget.as_bytes().div_ceil(block) + 1;
    let writing = u64::try_from(SPILL_QUEUE).unwrap() + 1;
    (in_use + writing) * heap(block)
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
            .is_none(),
        "evicted"
    );
    let stats = ring.stats();
    assert_eq!(stats.slots_exhausted, 0, "spare slots cover a short clip: {stats:?}");
    assert_intact(&clip);

    // A snapshot of the whole ring holds every slot: new blocks stay in RAM, within the budget.
    let all = everything(&mut ring);
    let mut peak = 0;
    for _ in 0..30 * GOP {
        feeder.push_frame(&mut ring);
        peak = peak.max(ring.memory().as_bytes());
    }
    let stats = ring.stats();
    assert!(stats.slots_exhausted > 0, "{stats:?}");
    assert!(peak <= overflow_limit(&ring, budget), "peak {peak}");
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

#[test]
fn a_failed_write_keeps_the_block_in_ram() {
    let (mut ring, mut feeder, budget) = owner_like();
    feeder.push(&mut ring, 5 * GOP);
    let store = ring.store.clone().unwrap();
    store.failing.store(true, Ordering::Relaxed);
    let mut peak = 0;
    for _ in 0..40 * GOP {
        feeder.push_frame(&mut ring);
        peak = peak.max(ring.memory().as_bytes());
    }
    let stats = ring.stats();
    assert!(stats.spill_failures > 0, "{stats:?}");
    assert!(stats.blocks_kept_in_ram >= stats.spill_failures, "{stats:?}");
    assert!(peak <= overflow_limit(&ring, budget), "peak {peak}");
    // Nothing was lost: the ring holds its budget's span and every packet reads back.
    assert_eq!(stats.dropped_before_keyframe + stats.budget_overflows, 0, "{stats:?}");
    assert!(ring.span() > TimeSpan::from_secs(15), "{}", ring.span());
    assert_intact(&everything(&mut ring));

    // The disk is back: new blocks spill, and the failed ones leave RAM as the ring evicts them.
    store.failing.store(false, Ordering::Relaxed);
    let spilled = ring.stats().blocks_spilled;
    feeder.push(&mut ring, 25 * GOP);
    assert!(ring.stats().blocks_spilled > spilled);
    assert!(ring.memory().as_bytes() <= ring.ram_limit(budget), "{}", ring.memory());
    assert_intact(&everything(&mut ring));
}

#[test]
fn a_stalled_spill_thread_fills_ram_only_up_to_the_budget() {
    let (mut ring, mut feeder, budget) = owner_like();
    feeder.push(&mut ring, 5 * GOP);
    ring.stalled = true;
    let mut peak = 0;
    for _ in 0..60 * GOP {
        feeder.push_frame(&mut ring);
        peak = peak.max(ring.memory().as_bytes());
    }
    let stats = ring.stats();
    assert!(stats.blocks_kept_in_ram > 0, "{stats:?}");
    assert!(peak <= overflow_limit(&ring, budget), "peak {peak}");
    assert_eq!(stats.dropped_before_keyframe + stats.budget_overflows, 0, "{stats:?}");
    assert!(ring.span() > TimeSpan::from_secs(15), "{}", ring.span());
    assert_intact(&everything(&mut ring));

    // The disk catches up: the waiting blocks are handed over again, newest first.
    ring.stalled = false;
    let spilled = ring.stats().blocks_spilled;
    feeder.push(&mut ring, 25 * GOP);
    assert!(ring.stats().blocks_spilled > spilled);
    assert!(ring.memory().as_bytes() <= ring.ram_limit(budget), "{}", ring.memory());
    assert_intact(&everything(&mut ring));
}
