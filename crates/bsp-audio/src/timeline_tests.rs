use super::*;

const RATE: u32 = 48_000;
const PACKET: u32 = 480;

fn start() -> Timestamp {
    Timestamp::from_hns(7_000_000_000)
}

/// The stamp of a frame position (in 48 kHz frames, may be fractional) after `start`.
#[expect(clippy::cast_possible_truncation, reason = "test stamps stay far below i64::MAX")]
fn at(frames: f64) -> Timestamp {
    start() + TimeSpan::from_hns((frames * 1e7 / f64::from(RATE)).round() as i64)
}

/// A deterministic jitter source (LCG) in hns within `±amplitude`.
struct Jitter(u64);

impl Jitter {
    #[expect(clippy::cast_possible_wrap, reason = "the value is reduced below 2^31 first")]
    fn next(&mut self, amplitude: i64) -> TimeSpan {
        self.0 =
            self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let unit = ((self.0 >> 33) % 2_000_001) as i64 - 1_000_000;
        TimeSpan::from_hns(unit * amplitude / 1_000_000)
    }
}

#[test]
fn an_hour_of_drifting_jittered_stamps_stays_within_two_ms_by_single_frame_corrections() {
    // (device clock error in ppm, expected repeats, expected drops). A fast device delivers
    // more frames than QPC time holds, so frames are dropped; a slow one gets repeats.
    for (ppm, want_repeated, want_dropped) in [(100.0, 0, 17_280), (-100.0, 17_280, 0)] {
        let rate_factor = 1.0 + ppm * 1e-6;
        let mut timeline = Timeline::new(RATE, start());
        let mut jitter = Jitter(42);
        let mut worst = TimeSpan::ZERO;
        for k in 0..360_000_u32 {
            let truth = f64::from(k) * f64::from(PACKET) / rate_factor;
            let stamp = at(truth) + jitter.next(2_500);
            let before = timeline.position();
            let placement = timeline.place(stamp, PACKET, false);
            // The first packet aligns the stream to its jittered stamp; nothing jumps after it.
            if k > 0 {
                assert_eq!((placement.silence, placement.skip), (0, 0), "no jump at packet {k}");
            }
            #[expect(clippy::cast_precision_loss, reason = "positions stay below 2^52")]
            let emitted_at = at(before as f64);
            worst = worst.max((emitted_at - at(truth)).abs());
        }
        let stats = timeline.stats();
        assert!(worst <= TimeSpan::from_millis(2), "{ppm} ppm: worst offset {worst:?}");
        assert_eq!(stats.resyncs, 0, "{ppm} ppm");
        let near = |got: u64, want: u64| got.abs_diff(want) <= 100;
        assert!(near(stats.repeated, want_repeated), "{ppm} ppm: repeated {}", stats.repeated);
        assert!(near(stats.dropped, want_dropped), "{ppm} ppm: dropped {}", stats.dropped);
    }
}

#[test]
fn a_paused_source_is_filled_with_exactly_the_missing_silence() {
    let mut timeline = Timeline::new(RATE, start());
    let mut frame = 0.0;
    for _ in 0..1000 {
        timeline.place(at(frame), PACKET, false);
        frame += f64::from(PACKET);
    }
    // 2.5 s without a packet, then the source continues on true time.
    frame += 2.5 * f64::from(RATE);
    let before = timeline.position();
    let placement = timeline.place(at(frame), PACKET, false);
    assert_eq!(placement, Placement { silence: 120_000, skip: 0, drift: Drift::None });
    #[expect(clippy::cast_precision_loss, reason = "positions stay below 2^52")]
    let first = at((before + placement.silence) as f64);
    assert_eq!(first, at(frame));
    assert_eq!((timeline.stats().gap_frames, timeline.stats().resyncs), (120_000, 1));
}

#[test]
fn a_clock_step_back_drops_only_the_overlap() {
    let mut timeline = Timeline::new(RATE, start());
    let mut frame = 0.0;
    for _ in 0..100 {
        timeline.place(at(frame), PACKET, false);
        frame += f64::from(PACKET);
    }
    // Every stamp from here on is 8 ms (384 frames) earlier.
    frame -= 384.0;
    let placement = timeline.place(at(frame), PACKET, false);
    assert_eq!(placement, Placement { silence: 0, skip: 384, drift: Drift::None });
    frame += f64::from(PACKET);
    let next = timeline.place(at(frame), PACKET, false);
    assert_eq!(next, Placement { silence: 0, skip: 0, drift: Drift::None });
    assert_eq!((timeline.stats().overlap_frames, timeline.stats().resyncs), (384, 1));
}

#[test]
fn a_flagged_discontinuity_jumps_even_inside_the_drift_band() {
    let shifted = |flag| {
        let mut timeline = Timeline::new(RATE, start());
        timeline.place(at(0.0), PACKET, false);
        // 2 ms (96 frames) late: inside RESYNC, so only the flag forces the jump.
        timeline.place(at(f64::from(PACKET) + 96.0), PACKET, flag)
    };
    assert_eq!(shifted(true), Placement { silence: 96, skip: 0, drift: Drift::None });
    assert_eq!(shifted(false).silence, 0);
}

#[test]
fn idle_fills_silence_up_to_the_hold_and_the_first_packet_lands_on_its_stamp() {
    let mut timeline = Timeline::new(RATE, start());
    // Nothing arrived for a second: fill up to now - 200 ms.
    assert_eq!(timeline.idle(at(48_000.0)), 38_400);
    assert_eq!(timeline.idle(at(48_000.0)), 0);
    // The first packet, captured 10 ms before now, jumps over the rest of the gap.
    let placement = timeline.place(at(47_520.0), PACKET, false);
    assert_eq!(placement.silence, 47_520 - 38_400);
    let stats = timeline.stats();
    // The first packet aligns the stream; that is not counted as a resync.
    assert_eq!((stats.idle_frames, stats.gap_frames, stats.resyncs), (38_400, 9_120, 0));
}

#[test]
fn restart_keeps_the_counters_and_places_the_next_packet_on_the_new_rate() {
    let mut timeline = Timeline::new(RATE, start());
    timeline.place(at(0.0), PACKET, false);
    timeline.place(at(2.0 * f64::from(RATE)), PACKET, false);
    let gaps = timeline.stats().gap_frames;
    timeline.restart(44_100, at(48_000.0));
    // 10 ms after the new segment's start at 44.1 kHz is frame 441.
    let placement = timeline.place(at(48_480.0), 441, false);
    assert_eq!(placement.silence, 441);
    assert_eq!(timeline.stats().gap_frames, gaps + 441);
}
