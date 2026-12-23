use std::cell::Cell;
use std::rc::Rc;

use bsp_capture::DELIVERY_ALLOWANCE;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};
use bsp_testkit::count_allocations;

use super::*;
use crate::stats::OuterStats;

/// An output target that returns to its pool when dropped, like a texture lease.
struct Target {
    id: u32,
    free: Rc<Cell<u32>>,
}

impl Drop for Target {
    fn drop(&mut self) {
        self.free.set(self.free.get() + 1);
    }
}

/// A pool of `free` targets and a converter that can be told to fail.
struct Pool {
    free: Rc<Cell<u32>>,
    next: u32,
    fail: bool,
}

impl Pool {
    fn new(targets: u32) -> Self {
        Self { free: Rc::new(Cell::new(targets)), next: 0, fail: false }
    }
}

impl Convert for Pool {
    type Source = u32;
    type Target = Target;

    fn acquire(&mut self) -> Option<Target> {
        let free = self.free.get().checked_sub(1)?;
        self.free.set(free);
        self.next += 1;
        Some(Target { id: self.next, free: Rc::clone(&self.free) })
    }

    fn convert(&mut self, _source: &u32, _target: &Target) -> bool {
        !self.fail
    }
}

const PERIOD: TimeSpan = TimeSpan::from_hns(166_667);

fn at(frame: i64) -> Timestamp {
    Timestamp::from_hns(1_000_000_000 + frame * 166_667)
}

/// Pops the hand-off: `(fresh, repeats)`.
fn drain(out: &EncodeHandOff<Target>) -> (u32, u32) {
    let (mut fresh, mut repeats) = (0, 0);
    while let Some(item) = out.pop() {
        match item {
            EncodeItem::Fresh { .. } => fresh += 1,
            EncodeItem::Repeat { .. } => repeats += 1,
        }
    }
    (fresh, repeats)
}

#[test]
fn arrivals_at_the_rate_become_fresh_items_and_the_hand_over_allocates_nothing() {
    let mut pacing = Pacing::new(FrameRate::fps(60), Pool::new(6)).unwrap();
    let out: EncodeHandOff<Target> = HandOff::new();
    let counters = StageCounters::default();
    // Warm-up: the first arrivals set the pacer's origin.
    for frame in 0..10 {
        pacing.arrive(at(frame), 0, &out);
        drain(&out);
    }
    let ((fresh, repeats), allocations) = count_allocations(|| {
        let (mut fresh, mut repeats) = (0, 0);
        for frame in 10..10_010 {
            // Jitter below half a period keeps arrivals one to one with slots.
            let jitter = TimeSpan::from_hns((frame % 7 - 3) * 10_000);
            pacing.arrive(at(frame) + jitter, 0, &out);
            pacing.tick(at(frame), &out);
            let (f, r) = drain(&out);
            fresh += f;
            repeats += r;
        }
        (fresh, repeats)
    });
    assert_eq!(allocations, 0);
    assert_eq!((fresh, repeats), (10_000, 0));
    pacing.publish(&counters);
    assert_eq!(counters.snapshot(OuterStats::default()).frames_dropped, 0);
}

#[test]
fn a_stall_repeats_the_last_frame_at_the_constant_rate() {
    let mut pacing = Pacing::new(FrameRate::fps(60), Pool::new(6)).unwrap();
    let out: EncodeHandOff<Target> = HandOff::new();
    let counters = StageCounters::default();
    pacing.arrive(at(0), 0, &out);
    pacing.arrive(at(1), 1, &out);
    assert_eq!(drain(&out), (1, 0));
    // No arrival after frame 1: once the delivery allowance has passed past each slot's window
    // and slack, slot 1 shows frame 1 and slots 2 to 10 repeat it.
    for frame in 2..=10 {
        pacing.tick(at(frame) + PERIOD + DELIVERY_ALLOWANCE, &out);
        drain(&out);
    }
    pacing.publish(&counters);
    let stats = counters.snapshot(OuterStats::default());
    assert_eq!(stats.frames_duplicated, 9);
    assert_eq!(stats.frames_dropped, 0);
}

#[test]
fn an_exhausted_output_pool_drops_the_oldest_queued_frame_then_repeats() {
    let mut pacing = Pacing::new(FrameRate::fps(60), Pool::new(2)).unwrap();
    let out: EncodeHandOff<Target> = HandOff::new();
    let counters = StageCounters::default();
    // Nobody drains: two fresh items hold both targets.
    for frame in 0..3 {
        pacing.arrive(at(frame), 0, &out);
    }
    // The third fresh slot takes the target of the oldest queued item.
    pacing.arrive(at(3), 0, &out);
    pacing.publish(&counters);
    assert_eq!(counters.snapshot(OuterStats::default()).frames_dropped, 1);
    let ids: Vec<u32> = std::iter::from_fn(|| out.pop())
        .map(|item| match item {
            EncodeItem::Fresh { target, .. } => target.id,
            EncodeItem::Repeat { .. } => 0,
        })
        .collect();
    assert_eq!(ids, [2, 3]);
    // A failed conversion repeats the slot and counts the frame as dropped.
    pacing.convert_mut().fail = true;
    pacing.arrive(at(4), 0, &out);
    pacing.publish(&counters);
    assert_eq!(counters.snapshot(OuterStats::default()).frames_dropped, 2);
    assert!(matches!(out.pop(), Some(EncodeItem::Repeat { .. })));
}

fn size(width: u32, height: u32) -> FrameSize {
    FrameSize::new(width, height)
}

fn ms(ms: i64) -> Timestamp {
    Timestamp::from_hns(ms * 10_000)
}

#[test]
fn the_target_size_keeps_the_setting_never_upscales_and_fits_the_encoder() {
    let native = OutputResolution::Native;
    let cases = [
        (size(1280, 720), native, None, size(1280, 720)),
        (size(2560, 1440), OutputResolution::Height(1080), None, size(1920, 1080)),
        (size(1280, 720), OutputResolution::Height(1080), None, size(1280, 720)),
        (size(1919, 1081), native, None, size(1918, 1080)),
        // Within NVENC's AV1 maximum, the tighter axis decides, both sides even.
        (size(9000, 2000), native, Some(size(8192, 8192)), size(8192, 1820)),
        (size(3000, 9001), native, Some(size(8192, 4096)), size(1364, 4096)),
        (size(2560, 1440), native, Some(size(8192, 8192)), size(2560, 1440)),
    ];
    for (content, setting, max, expected) in cases {
        let got = target_size(content, setting, max, 2).unwrap();
        assert_eq!(got, expected, "{content} {setting:?} {max:?}");
        assert!(got.is_even() && got.width <= content.width && got.height <= content.height);
    }
    // AMD's AV1 encoder codes widths in steps of 8: the screen sizes stay, a window's is floored.
    for (width, floored) in [(1920, 1920), (2560, 2560), (3440, 3440), (1366, 1360)] {
        let got = target_size(size(width, 768), native, None, 8).unwrap();
        assert_eq!(got, size(floored, 768));
    }
}

#[test]
fn a_larger_size_is_followed_once_it_held_a_second_and_a_smaller_one_never() {
    let mut follow = SizeFollow::default();
    let (small, large) = (size(1280, 720), size(2560, 1440));
    assert_eq!(follow.grow(small, small, ms(0)), None, "the same size");
    assert_eq!(follow.grow(large, small, ms(100)), None, "the hold starts");
    assert_eq!(follow.grow(large, small, ms(1_099)), None);
    assert_eq!(follow.grow(large, small, ms(1_100)), Some(large), "held for a second");
    assert_eq!(follow.grow(large, small, ms(1_200)), Some(large), "asked until taken");
    assert_eq!(follow.grow(large, large, ms(1_300)), None, "taken");
    // A shrink keeps the current output; a step back in between restarts the hold.
    assert_eq!(follow.grow(small, large, ms(2_000)), None);
    assert_eq!(follow.grow(large, small, ms(3_000)), None);
    assert_eq!(follow.grow(small, small, ms(3_500)), None);
    assert_eq!(follow.grow(large, small, ms(4_000)), None, "the hold starts again");
    assert_eq!(follow.grow(large, small, ms(4_999)), None);
    // A larger target while the hold runs starts it again.
    let larger = size(3840, 2160);
    assert_eq!(follow.grow(larger, small, ms(4_999)), None);
    assert_eq!(follow.grow(larger, small, ms(5_999)), Some(larger));
    // Larger on one axis and smaller on the other is no growth: it is scaled into the output.
    assert_eq!(follow.grow(size(1920, 600), small, ms(9_000)), None);
    assert_eq!(follow.grow(size(1920, 600), small, ms(20_000)), None);
    // Larger on one axis and the same on the other is.
    let taller = size(1280, 1024);
    assert_eq!(follow.grow(taller, small, ms(21_000)), None);
    assert_eq!(follow.grow(taller, small, ms(22_000)), Some(taller));
}

#[test]
fn the_output_size_is_set_by_the_first_frame_and_grows_only_when_the_encoder_takes_it() {
    let output = OutputSize::default();
    let (small, large) = (size(1280, 720), size(2560, 1440));
    assert_eq!(output.current(), None);
    assert_eq!(output.start(small), small);
    assert_eq!(output.start(large), small, "a later frame or a rebuild keeps the size");
    output.propose(Some(large));
    assert_eq!(output.current(), Some(small), "asked, not taken");
    output.propose(None);
    assert_eq!(output.accept(), None, "the question was taken back");
    output.propose(Some(large));
    assert_eq!(output.proposal(), Some(large));
    assert_eq!(output.accept(), Some(large));
    assert_eq!((output.current(), output.proposal()), (Some(large), None));
    assert_eq!(output.max(), None);
    output.set_max(size(8192, 8192));
    assert_eq!(output.max(), Some(size(8192, 8192)));
}
