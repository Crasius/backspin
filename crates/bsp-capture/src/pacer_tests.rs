use bsp_model::time::{HNS_PER_SEC, TimeSpan, Timestamp};
use bsp_model::units::FrameRate;
use bsp_testkit::{CountingAllocator, count_allocations};

use super::{DELIVERY_ALLOWANCE, FramePacer, Paced, PacerStats};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator;

/// A fixed QPC origin far from zero, like a machine that has been up for a while.
const ORIGIN: i64 = 123_456_789_000;

/// A deterministic xorshift generator, so every run sees the same jitter.
struct Jitter(u64);

impl Jitter {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// Uniform in `lo..=hi`.
    fn between(&mut self, lo: i64, hi: i64) -> i64 {
        let span = u64::try_from(hi - lo + 1).unwrap();
        lo + i64::try_from(self.next() % span).unwrap()
    }

    /// One of `choices`, uniformly.
    fn pick(&mut self, choices: &[u32]) -> u32 {
        let len = u64::try_from(choices.len()).unwrap();
        choices[usize::try_from(self.next() % len).unwrap()]
    }
}

/// Arrival `i` of a steady `fps` stream, rounded to 100 ns like a real `SystemRelativeTime`.
fn steady(i: i64, fps: i64) -> i64 {
    (2 * i * HNS_PER_SEC + fps) / (2 * fps)
}

fn at(hns: i64) -> Timestamp {
    Timestamp::from_hns(ORIGIN + hns)
}

#[derive(Debug, Default)]
struct Outcome {
    /// `(slot, at, frame, repeat)` in emission order.
    frames: Vec<(u64, Timestamp, usize, bool)>,
    dropped: Vec<usize>,
}

impl Outcome {
    fn record(&mut self, paced: Paced<usize>) {
        match paced {
            Paced::Frame { slot, at, frame, repeat } => self.frames.push((slot, at, frame, repeat)),
            Paced::Dropped(frame) => self.dropped.push(frame),
        }
    }
}

/// Paces `arrivals` (100 ns after the origin) at `rate`, the consumer's tick at each arrival.
fn pace(rate: FrameRate, arrivals: &[i64]) -> (Outcome, PacerStats) {
    let mut pacer = FramePacer::new(rate).unwrap();
    let mut outcome = Outcome::default();
    for (id, &offset) in arrivals.iter().enumerate() {
        pacer.push(at(offset), id, &mut |p| outcome.record(p));
        pacer.advance(at(offset), &mut |p| outcome.record(p));
    }
    pacer.finish(&mut |p| outcome.record(p));
    (outcome, pacer.stats())
}

/// The WGC stamps of a game presenting `frames` frames at `fps`, each 0.3 ms after its due time:
/// shown at the next refresh of a `hz` display and stamped `late(n)` refreshes after it (the
/// composition jitter of the module doc, Windows), as offsets from the first stamp.
fn composed(fps: FrameRate, hz: u32, frames: u64, mut late: impl FnMut(u64) -> u32) -> Vec<i64> {
    let (num, den, hz) = (i128::from(fps.num), i128::from(fps.den), i128::from(hz));
    let unit = i128::from(HNS_PER_SEC);
    let stamps: Vec<i64> = (0..frames)
        .map(|n| {
            let due = i128::from(n) * den * unit + 3_000 * num;
            // The first refresh at or after `due / num` (100 ns), then the late ones.
            let refresh = (due * hz + num * unit - 1) / (num * unit) + i128::from(late(n));
            i64::try_from((2 * refresh * unit + hz) / (2 * hz)).unwrap()
        })
        .collect();
    stamps.iter().map(|s| s - stamps[0]).collect()
}

/// Whether every slot from 0 on is stamped on its exact grid point (within the 100 ns rounding).
fn on_the_grid(outcome: &Outcome, rate: FrameRate) -> bool {
    let (num, den) = (i128::from(rate.num), i128::from(rate.den) * i128::from(HNS_PER_SEC));
    outcome.frames.iter().enumerate().all(|(n, &(slot, stamp, _, _))| {
        let error = 2 * i128::from(stamp.as_hns() - ORIGIN) * num - 2 * i128::from(slot) * den;
        slot == u64::try_from(n).unwrap() && error.abs() <= num
    })
}

#[test]
fn vrr_arrivals_between_100_and_240_hz_become_a_steady_144_fps() {
    let rate = FrameRate::fps(144);
    let mut jitter = Jitter(0x9E37_79B9_7F4A_7C15);
    let mut arrivals = Vec::new();
    let mut offset = 0_i64;
    while offset < 10 * HNS_PER_SEC {
        arrivals.push(offset);
        offset += jitter.between(HNS_PER_SEC / 240, HNS_PER_SEC / 100);
    }
    let (outcome, stats) = pace(rate, &arrivals);

    assert!(on_the_grid(&outcome, rate), "every slot from 0 on, stamped on its grid point");
    // Frames keep their order; a repeat shows the slot before's frame again.
    let mut previous: Option<usize> = None;
    for &(slot, _, frame, repeat) in &outcome.frames {
        if repeat {
            assert_eq!(Some(frame), previous, "slot {slot} repeats the frame before it");
        } else {
            assert!(previous.is_none_or(|p| frame > p), "slot {slot} shows a newer frame");
        }
        previous = Some(frame);
    }
    // A fresh slot's frame was captured within one and a half periods of the slot's stamp.
    let den = i128::from(HNS_PER_SEC);
    for &(slot, _, frame, _) in outcome.frames.iter().filter(|f| !f.3) {
        let error = 2 * i128::from(arrivals[frame]) * 144 - 2 * i128::from(slot) * den;
        assert!(error.abs() <= 3 * den, "slot {slot} shows frame {frame}");
    }
    // Every arrival comes back exactly once: shown fresh or dropped.
    let mut returned: Vec<usize> =
        outcome.frames.iter().filter(|f| !f.3).map(|f| f.2).chain(outcome.dropped).collect();
    returned.sort_unstable();
    assert_eq!(returned, (0..arrivals.len()).collect::<Vec<_>>());

    let slots = u64::try_from(outcome.frames.len()).unwrap();
    assert_eq!(stats.fresh + stats.duplicated, slots);
    assert_eq!(stats.fresh + stats.dropped, u64::try_from(arrivals.len()).unwrap());
    assert_eq!(stats.late, 0);
    // Both sides of 144 Hz occur in the input, so both corrections must have happened.
    assert!(stats.duplicated > 0 && stats.dropped > 0, "{stats:?}");
}

/// The arrival offsets of a fixture in `tests/fixtures` (its README says where they come from).
fn fixture(name: &str) -> Vec<i64> {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    let text =
        std::fs::read_to_string(std::path::Path::new(&dir).join("tests/fixtures").join(name));
    text.unwrap()
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| line.parse().unwrap())
        .collect()
}

/// Regression: the pacer of the engine's end-to-end check repeated 26 slots and dropped 27 of
/// these 743 arrivals of a steady 60 fps window, because its windows kept the first arrival's
/// phase (module doc, Windows).
#[test]
fn recorded_arrivals_of_a_steady_60_fps_window_show_every_frame_once() {
    let arrivals = fixture("wgc_arrivals_60fps_240hz_loaded.txt");
    assert_eq!(arrivals.len(), 743);

    let (outcome, stats) = pace(FrameRate::fps(60), &arrivals);
    assert_eq!((stats.fresh, stats.duplicated, stats.dropped, stats.late), (743, 0, 0, 0));
    // The phase keeps each frame within 12.5 ms, three refreshes of the 240 Hz display, of its
    // slot's stamp.
    for &(slot, stamp, frame, _) in &outcome.frames {
        let error = arrivals[frame] - (stamp.as_hns() - ORIGIN);
        assert!(error.abs() <= 125_000, "slot {slot}: frame {frame} off by {error}");
    }
}

/// Regression: in this run the compositor stamped a frame up to a period late about six times a
/// second, and the next ones caught up half a period apart; without the catch-up (module doc)
/// the pacer repeated 60 slots and dropped 61 of these 744 arrivals. The one drop left is at
/// the start, where the first arrival lies half a period off the stream.
#[test]
fn recorded_arrivals_with_late_compositions_and_catch_ups_keep_their_frames() {
    let arrivals = fixture("wgc_arrivals_60fps_240hz_late_compositions.txt");
    assert_eq!(arrivals.len(), 744);
    let (outcome, stats) = pace(FrameRate::fps(60), &arrivals);
    assert_eq!((stats.fresh, stats.duplicated, stats.dropped, stats.late), (743, 0, 1, 0));
    assert!(outcome.dropped.iter().all(|&frame| frame < 10), "{:?}", outcome.dropped);
    assert!(on_the_grid(&outcome, FrameRate::fps(60)));
}

/// A frame stamped a period late, the next one half a period late: the late frame moves back
/// into the slot it missed instead of leaving it to a duplicate and costing a drop later
/// (module doc, Catch-up). A frame the game never rendered still costs one duplicate, in its
/// slot or, when the next frame moves back into that, in the next one.
#[test]
fn a_frame_composed_a_period_late_moves_back_when_the_next_ones_catch_up() {
    let rate = FrameRate::fps(60);
    let period = steady(1, 60);
    let late: Vec<i64> = (0..600)
        .map(|i| match i {
            300 => steady(300, 60) + period,
            301 => steady(301, 60) + period / 2,
            _ => steady(i, 60),
        })
        .collect();
    let (outcome, stats) = pace(rate, &late);
    assert_eq!((stats.fresh, stats.duplicated, stats.dropped, stats.late), (600, 0, 0, 0));
    let (slot, _, frame, repeat) = outcome.frames[300];
    assert_eq!((slot, frame, repeat), (300, 300, false), "the late frame keeps its slot");

    let skipped: Vec<i64> = (0..600).filter(|&i| i != 300).map(|i| steady(i, 60)).collect();
    let (outcome, stats) = pace(rate, &skipped);
    assert_eq!((stats.fresh, stats.duplicated, stats.dropped, stats.late), (599, 1, 0, 0));
    let repeats: Vec<u64> = outcome.frames.iter().filter(|f| f.3).map(|f| f.0).collect();
    assert!(repeats == [300] || repeats == [301], "repeated slots {repeats:?}");
}

/// Regression for the cause above, on synthetic stamps: a game at the output rate whose frames
/// WGC stamps one or two refreshes late now and then, the first arrival among the late ones.
#[test]
fn refresh_jitter_at_the_output_rate_never_trades_a_frame_for_a_duplicate() {
    // (rate, display Hz, refreshes late to choose from, the first arrival's)
    let cases: [(u32, u32, &[u32], u32); 3] = [
        (60, 240, &[0, 0, 0, 1, 1, 2], 2),
        (60, 165, &[0, 0, 0, 1], 1),
        (120, 240, &[0, 0, 0, 1], 1),
    ];
    for (fps, hz, lates, first) in cases {
        let rate = FrameRate::fps(fps);
        let frames = u64::from(fps) * 60;
        let mut jitter = Jitter(0x2545_F491_4F6C_DD1D);
        let arrivals =
            composed(rate, hz, frames, |n| if n == 0 { first } else { jitter.pick(lates) });
        let (outcome, stats) = pace(rate, &arrivals);
        assert!(on_the_grid(&outcome, rate), "{fps} fps on {hz} Hz");
        assert_eq!(
            (stats.fresh, stats.duplicated, stats.dropped),
            (frames, 0, 0),
            "{fps} fps on {hz} Hz"
        );
    }
}

#[test]
fn a_game_slightly_slower_than_the_rate_costs_one_duplicate_per_period_of_drift() {
    // A minute at 59.94 fps falls 3.6 periods behind the 60 fps grid.
    let rate = FrameRate::fps(60);
    let mut jitter = Jitter(0xD1B5_4A32_D192_ED03);
    let arrivals =
        composed(FrameRate::new(60_000, 1001), 240, 3596, |_| jitter.pick(&[0, 0, 0, 1]));
    let (outcome, stats) = pace(rate, &arrivals);
    assert!(on_the_grid(&outcome, rate));
    assert_eq!((stats.fresh, stats.dropped, stats.late), (3596, 0, 0));
    assert!(stats.duplicated <= 4, "{stats:?}");
}

#[test]
fn a_two_second_stall_repeats_the_last_frame_at_the_rate() {
    let fps = 144;
    let period = HNS_PER_SEC / fps;
    let mut pacer = FramePacer::new(FrameRate::fps(144)).unwrap();
    let mut outcome = Outcome::default();
    for i in 0..144 {
        pacer.push(at(steady(i, fps)), usize::try_from(i).unwrap(), &mut |p| outcome.record(p));
    }
    // No frame for two seconds; the consumer's tick still runs every 10 ms.
    let (resume, tick) = (144 + 288, 10 * HNS_PER_SEC / 1000);
    let mut now = steady(143, fps);
    while now < steady(resume, fps) {
        pacer.advance(at(now), &mut |p| outcome.record(p));
        now += tick;
    }
    let repeated_in_stall = outcome.frames.iter().filter(|f| f.3).count();
    for i in resume..resume + 144 {
        pacer.push(at(steady(i, fps)), usize::try_from(i).unwrap(), &mut |p| outcome.record(p));
    }
    pacer.finish(&mut |p| outcome.record(p));

    // The stall's slots were emitted while it lasted, not only when frames came back: all but
    // those within the slack and the delivery allowance of its end.
    let waiting = (DELIVERY_ALLOWANCE.as_hns() + period + tick) / period + 1;
    let waiting = usize::try_from(waiting).unwrap();
    assert!(repeated_in_stall >= 288 - waiting, "only {repeated_in_stall} duplicates in the stall");
    let repeats: Vec<_> = outcome.frames.iter().filter(|f| f.3).collect();
    assert_eq!(repeats.len(), 288);
    assert!(repeats.iter().all(|f| f.2 == 143), "a stall repeats the last frame before it");
    let stats = pacer.stats();
    assert_eq!((stats.fresh, stats.duplicated, stats.dropped, stats.late), (288, 288, 0, 0));
    // The output stays on the grid across the stall: 576 slots, one period apart.
    let last = outcome.frames.last().unwrap();
    assert_eq!(last.0, 575);
    assert!((last.1.as_hns() - ORIGIN - 575 * period).abs() < period);
}

#[test]
fn a_burst_keeps_only_the_newest_arrival_of_its_slot() {
    let fps = 144;
    let quarter = HNS_PER_SEC / fps / 4;
    let mut arrivals: Vec<i64> = (0..100).map(|i| steady(i, fps)).collect();
    // Nine more frames inside slot 50, after its regular one and before its last quarter.
    let burst: Vec<i64> = (1..=9).map(|k| steady(50, fps) + k * quarter / 9).collect();
    arrivals.splice(51..51, burst);

    let mut pacer = FramePacer::new(FrameRate::fps(144)).unwrap();
    let mut outcome = Outcome::default();
    for (id, &offset) in arrivals.iter().enumerate() {
        pacer.push(at(offset), id, &mut |p| outcome.record(p));
    }
    pacer.finish(&mut |p| outcome.record(p));

    assert_eq!(outcome.dropped, (50..59).collect::<Vec<_>>());
    assert_eq!(outcome.frames[50], (50, outcome.frames[50].1, 59, false));
    let stats = pacer.stats();
    assert_eq!((stats.fresh, stats.duplicated, stats.dropped), (100, 0, 9));
}

#[test]
fn an_hour_of_arrivals_stays_on_the_exact_grid() {
    // (rate, frames in one hour, the hour's last slot offset in 100 ns, jitter bound)
    let cases = [
        (FrameRate::fps(144), 518_400_i64, 3600 * HNS_PER_SEC, 0_i64),
        // Jitter below half a period never changes a slot.
        (FrameRate::fps(144), 518_400, 3600 * HNS_PER_SEC, 34_000),
        (FrameRate::new(60_000, 1001), 215_784, 35_999_964_000, 0),
    ];
    for (rate, frames, last_offset, bound) in cases {
        let (num, den) = (i64::from(rate.num), i64::from(rate.den));
        let mut jitter = Jitter(0x2545_F491_4F6C_DD1D);
        let mut pacer = FramePacer::new(rate).unwrap();
        let mut next = 0_u64;
        let mut last_stamp = Timestamp::default();
        let mut check = |p: Paced<i64>| {
            let Paced::Frame { slot, at: stamp, frame, repeat } = p else { panic!("{p:?}") };
            assert_eq!((slot, u64::try_from(frame).unwrap(), repeat), (next, next, false));
            next += 1;
            last_stamp = stamp;
        };
        for i in 0..=frames {
            let exact = (2 * i * den * HNS_PER_SEC + num) / (2 * num);
            let wobble = if i == 0 { 0 } else { jitter.between(-bound, bound) };
            pacer.push(at(exact + wobble), i, &mut check);
        }
        pacer.finish(&mut check);
        assert_eq!(last_stamp, at(last_offset), "{rate:?} drifted over an hour");
        let stats = pacer.stats();
        assert_eq!((stats.duplicated, stats.dropped, stats.late), (0, 0, 0), "{rate:?}");
    }
}

#[test]
fn late_and_backward_arrivals_are_dropped_not_reordered() {
    let period = HNS_PER_SEC / 144;
    let mut pacer = FramePacer::new(FrameRate::fps(144)).unwrap();
    let mut outcome = Outcome::default();
    let mut push = |pacer: &mut FramePacer<usize>, offset: i64, id: usize| {
        pacer.push(at(offset), id, &mut |p| outcome.record(p));
    };
    push(&mut pacer, 0, 0);
    push(&mut pacer, period, 1); // closes slot 0
    push(&mut pacer, 0, 2); // slot 0 is final: late
    push(&mut pacer, 3 * period, 3); // closes slot 1 (frame 1); slot 2 stays open (Catch-up)
    push(&mut pacer, 3 * period - period / 3, 4); // stamped before frame 3, same slot: late
    push(&mut pacer, -period, 5); // before the origin
    pacer.finish(&mut |p| outcome.record(p));

    assert_eq!(outcome.dropped, [2, 4, 5]);
    let shown: Vec<(u64, usize, bool)> = outcome.frames.iter().map(|f| (f.0, f.2, f.3)).collect();
    assert_eq!(shown, [(0, 0, false), (1, 1, false), (2, 1, true), (3, 3, false)]);
    assert_eq!(pacer.stats().late, 3);
}

#[test]
fn pacing_allocates_nothing_in_steady_state() {
    let mut pacer = FramePacer::new(FrameRate::fps(144)).unwrap();
    let mut jitter = Jitter(0xD1B5_4A32_D192_ED03);
    let mut shown = 0_u64;
    let mut offset = 0_i64;
    let mut step = |pacer: &mut FramePacer<u32>, id: u32| {
        offset += jitter.between(HNS_PER_SEC / 240, HNS_PER_SEC / 100);
        let mut count = |p: Paced<u32>| shown += u64::from(matches!(p, Paced::Frame { .. }));
        pacer.push(at(offset), id, &mut count);
        pacer.advance(at(offset), &mut count);
    };
    for id in 0..100 {
        step(&mut pacer, id);
    }
    let ((), allocations) = count_allocations(|| {
        for id in 100..10_100 {
            step(&mut pacer, id);
        }
    });
    assert_eq!(allocations, 0);
    assert!(pacer.stats().fresh > 9_000);
}

/// The consumer sleeps until [`FramePacer::next_close`]: nothing closes before it, a slot closes
/// at it, for whole and broken rates, with a pending arrival, in a stall and after jitter moved
/// the phase.
#[test]
fn the_next_close_is_the_first_moment_that_closes_a_slot() {
    let tick = TimeSpan::from_hns(1);
    for rate in [FrameRate::new(60, 1), FrameRate::new(144, 1), FrameRate::new(60_000, 1001)] {
        let mut pacer = FramePacer::new(rate).unwrap();
        assert_eq!(pacer.next_close(), None, "{rate:?}: no slot is open before the first arrival");
        let period = rate.frame_duration().as_hns();
        let mut jitter = Jitter(0x1234_5678);
        let mut stamp = 0;
        for id in 0..400_usize {
            pacer.push(at(stamp), id, &mut |_| {});
            // Every tenth arrival is followed by a stall of a few slots.
            for _ in 0..if id % 10 == 0 { 4 } else { 1 } {
                let close = pacer.next_close().unwrap();
                let mut closed = 0;
                pacer.advance(close - tick, &mut |_| closed += 1);
                assert_eq!(closed, 0, "{rate:?}: arrival {id}: nothing closes before it");
                assert_eq!(pacer.next_close(), Some(close), "{rate:?}: arrival {id}");
                if id % 10 == 0 {
                    pacer.advance(close, &mut |_| closed += 1);
                    assert_eq!(closed, 1, "{rate:?}: arrival {id}: one slot closes at it");
                    stamp = close.since(at(0)).as_hns();
                }
            }
            stamp += period + jitter.between(-period / 5, period / 5);
        }
    }
}
