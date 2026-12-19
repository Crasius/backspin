//! Must-tests of new limits for a running ring (`ReplayRing::set_limits`; crate doc, New limits
//! while it runs), in memory mode and in SSD mode: the packets the new limits still hold stay and
//! read back, the RAM follows a smaller budget, and a larger one fills without losing a packet.

use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use crate::spill_slots;
use crate::tests::{Feeder, GOP, MODES, Mode, TestRing, assert_intact, everything, is_gop_start};

/// 1.24 MB a second: 6 MiB hold about 5 s of it.
fn feeder() -> Feeder {
    Feeder::new(40_000, 8_000, 400)
}

const LONG: TimeSpan = TimeSpan::from_secs(600);

#[test]
fn a_smaller_budget_evicts_the_oldest_gops_keeps_the_newest_and_gives_its_ram_back() {
    for mode in MODES {
        let (large, small) = (ByteSize::from_mib(24), ByteSize::from_mib(8));
        let mut ring = TestRing::new(mode, large, LONG);
        let mut feeder = feeder();
        feeder.push(&mut ring, 30 * GOP);
        let before = ring.span();
        assert!(before > TimeSpan::from_secs(15), "{mode:?} {before}");
        let ram_before = ring.memory().as_bytes();

        assert_eq!(ring.budget(), large, "{mode:?}");
        let released = ring.set_limits(small, LONG);
        assert_eq!(ring.budget(), small, "{mode:?}");
        let span = ring.span();
        assert!(span > TimeSpan::from_secs(4) && span < TimeSpan::from_secs(8), "{mode:?} {span}");
        let all = everything(&mut ring);
        assert!(is_gop_start(all.start()), "{mode:?} starts at {:?}", all.start());
        assert_eq!(all.iter().last().map(|p| p.pts), Some(feeder.newest()), "{mode:?}");
        assert_intact(&all);
        drop(all);
        let limit = ring.ram_limit(small);
        assert!(ring.memory().as_bytes() <= limit, "{mode:?} {}", ring.memory());
        if mode == Mode::Memory {
            // What the pool held above the new budget came back for the caller to free.
            let freed = ram_before - ring.memory().as_bytes();
            assert_eq!(released.bytes().as_bytes(), freed, "{mode:?}");
            assert!(freed > large.as_bytes() / 2, "{mode:?} {freed}");
        } else {
            assert_eq!(released.bytes(), ByteSize::from_bytes(0), "SSD mode's RAM is the same");
        }
        drop(released);

        // It goes on within the smaller budget, with the blocks it kept.
        let allocated = ring.stats().blocks_allocated;
        for _ in 0..20 * GOP {
            feeder.push_frame(&mut ring);
            assert!(ring.memory().as_bytes() <= limit, "{mode:?}");
        }
        let stats = ring.stats();
        assert_eq!(stats.blocks_allocated, allocated, "{mode:?} no new block");
        assert_eq!(stats.budget_overflows + stats.dropped_before_keyframe, 0, "{mode:?} {stats:?}");
        assert!(ring.span() < TimeSpan::from_secs(8), "{mode:?} {}", ring.span());
        assert_intact(&everything(&mut ring));
    }
}

#[test]
fn a_shorter_span_evicts_at_once_and_a_longer_one_fills_up_again() {
    for mode in MODES {
        let budget = ByteSize::from_mib(64);
        let mut ring = TestRing::new(mode, budget, TimeSpan::from_secs(10));
        let mut feeder = feeder();
        feeder.push(&mut ring, 20 * GOP + 37);
        assert!(ring.span() >= TimeSpan::from_secs(10), "{mode:?} {}", ring.span());

        drop(ring.set_limits(budget, TimeSpan::from_secs(4)));
        let span = ring.span();
        assert!(span >= TimeSpan::from_secs(4) && span < TimeSpan::from_secs(5), "{mode:?} {span}");
        // A clip of the whole new span still starts at a keyframe at or before its start.
        let start = feeder.newest() - TimeSpan::from_secs(4);
        let clip = ring.snapshot(start, feeder.newest(), feeder.newest()).unwrap();
        assert!(clip.start() <= start, "{mode:?}");
        assert_intact(&clip);
        drop(clip);

        let evicted = ring.stats().packets_evicted;
        drop(ring.set_limits(budget, TimeSpan::from_secs(8)));
        assert_eq!(ring.stats().packets_evicted, evicted, "{mode:?} a longer span evicts nothing");
        feeder.push(&mut ring, 10 * GOP);
        let span = ring.span();
        assert!(span >= TimeSpan::from_secs(8) && span < TimeSpan::from_secs(9), "{mode:?} {span}");
        assert_intact(&everything(&mut ring));
    }
}

#[test]
fn a_larger_budget_holds_more_without_losing_a_packet() {
    for mode in MODES {
        let (small, large) = (ByteSize::from_mib(6), ByteSize::from_mib(18));
        let mut ring = TestRing::with_room(mode, small, LONG, large);
        let mut feeder = feeder();
        feeder.push(&mut ring, 30 * GOP);
        assert!(ring.span() < TimeSpan::from_secs(6), "{mode:?} {}", ring.span());
        let evicted = ring.stats().packets_evicted;

        let released = ring.set_limits(large, LONG);
        assert_eq!(released.bytes(), ByteSize::from_bytes(0), "{mode:?}");
        assert_eq!(ring.stats().packets_evicted, evicted, "{mode:?} nothing leaves");
        let limit = ring.ram_limit(large);
        // Until the larger budget is full no packet leaves.
        for _ in 0..8 * GOP {
            feeder.push_frame(&mut ring);
            assert!(ring.memory().as_bytes() <= limit, "{mode:?}");
        }
        assert_eq!(ring.stats().packets_evicted, evicted, "{mode:?} still filling");
        feeder.push(&mut ring, 22 * GOP);
        let span = ring.span();
        assert!(span > TimeSpan::from_secs(12), "{mode:?} {span}");
        let stats = ring.stats();
        assert_eq!(stats.budget_overflows + stats.dropped_before_keyframe, 0, "{mode:?} {stats:?}");
        assert_eq!(stats.blocks_kept_in_ram + stats.slots_exhausted, 0, "{mode:?} {stats:?}");
        if let Some(store) = &ring.store {
            let block = ring.block_size();
            let old = usize::try_from(spill_slots(small, block)).unwrap();
            assert!(store.written() > old, "the new slots hold blocks: {}", store.written());
        }
        // Full again: it reuses its blocks and slots.
        let allocated = ring.stats().blocks_allocated;
        feeder.push(&mut ring, 30 * GOP);
        let stats = ring.stats();
        assert_eq!(stats.blocks_allocated, allocated, "{mode:?} no new block");
        assert_eq!(stats.slots_exhausted, 0, "{mode:?} {stats:?}");
        assert!(ring.memory().as_bytes() <= limit, "{mode:?} {}", ring.memory());

        // A snapshot holds the slots the ring grew into like any other, and reads them.
        let all = everything(&mut ring);
        feeder.push(&mut ring, 2 * GOP);
        assert_intact(&all);
        drop(all);
        assert_eq!(ring.stats().slots_exhausted, 0, "{mode:?}");
        assert_intact(&everything(&mut ring));
    }
}

/// A file that was not made longer first: the blocks without a slot stay in RAM, counted, and
/// no packet is lost (`crate::spill`, Overflow).
#[test]
fn a_larger_budget_without_its_slots_keeps_the_blocks_in_ram() {
    let (small, large) = (ByteSize::from_mib(6), ByteSize::from_mib(18));
    let mut ring = TestRing::new(Mode::Ssd, small, LONG);
    let mut feeder = feeder();
    feeder.push(&mut ring, 10 * GOP);
    drop(ring.set_limits(large, LONG));
    feeder.push(&mut ring, 40 * GOP);
    let stats = ring.stats();
    assert!(stats.spill_failures > 0, "{stats:?}");
    assert!(stats.blocks_kept_in_ram >= stats.spill_failures, "{stats:?}");
    assert_eq!(stats.budget_overflows + stats.dropped_before_keyframe, 0, "{stats:?}");
    assert!(ring.span() > TimeSpan::from_secs(12), "{}", ring.span());
    assert_intact(&everything(&mut ring));
}
