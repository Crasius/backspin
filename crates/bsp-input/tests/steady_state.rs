//! RS-ENG-02 and PL-03: what the recorder's window thread calls for every Raw Input report, and
//! its `bsp-analog` thread for every report of a keyboard with analog keys, allocates nothing
//! once the log is made. Each test warms the path up, then runs 10 000 steps under the counting
//! allocator.

use bsp_input::analog::{Decoder, Protocol};
use bsp_input::{Buttons, Capture, InputLog, KeyReport, LogWriter, MouseReport, Track};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const STEPS: u32 = 10_000;
/// What a session with the default settings records.
const CAPTURE: Capture = Capture { mouse: true, keys: KeySet::LEFT_HAND, depth: true };

fn at(ms: u32) -> Timestamp {
    Timestamp::from_hns(1_000_000_000 + i64::from(ms) * 10_000)
}

/// One millisecond of a busy fight: a movement, at times a click, a key change, a typed line
/// that trips the typing guard, a focus change and the timer's tick.
fn step(writer: &mut LogWriter, t: u32) {
    let stamp = at(t);
    writer.mouse(stamp, MouseReport::moved(3, -2));
    let button = |pressed, released| MouseReport { pressed, released, ..MouseReport::moved(0, 0) };
    match t % 1000 {
        100 => writer.mouse(stamp, button(Buttons::LEFT, Buttons::NONE)),
        180 => writer.mouse(stamp, button(Buttons::NONE, Buttons::LEFT)),
        300 => writer.key(stamp, KeyReport::of(KeyPos::W, 0x57, true)),
        600 => writer.key(stamp, KeyReport::of(KeyPos::W, 0x57, false)),
        _ => {}
    }
    match t % 4000 {
        // Enter, a letter outside the capture set, Enter: the guard erases and marks.
        2000 | 2400 => writer.key(stamp, KeyReport::of(KeyPos::ENTER, KeyReport::VK_ENTER, true)),
        2010 | 2410 => writer.key(stamp, KeyReport::of(KeyPos::ENTER, KeyReport::VK_ENTER, false)),
        2200 => writer.key(stamp, KeyReport::of(KeyPos::new(0x26, false), 0x4C, true)),
        2250 => writer.key(stamp, KeyReport::of(KeyPos::new(0x26, false), 0x4C, false)),
        3500 => writer.set_focus(stamp, false),
        3600 => writer.set_focus(stamp, true),
        _ => {}
    }
    if t.is_multiple_of(100) {
        writer.tick(stamp);
    }
}

/// The bytes of a Wooting report in the millisecond `t`: W and A, each at a depth that
/// changes with every report, and a key outside the capture set.
fn report(t: u32) -> [u8; 16] {
    let value = |step: u32| u16::try_from(t.wrapping_mul(step) % 1024).unwrap_or(0) << 6;
    let ([w_low, w_high], [a_low, a_high]) = (value(7).to_le_bytes(), value(13).to_le_bytes());
    [0, 0x1A, w_low, w_high, 0, 0x04, a_low, a_high, 0, 0x0B, 0xC0, 0xFF, 0, 0, 0, 0]
}

#[test]
fn pushing_a_keyboards_reports_into_the_depth_ring_allocates_nothing() {
    let (mut writer, mut depth, reader) =
        InputLog::start_with_depth(at(0), TimeSpan::from_secs(120));
    writer.set_capture(at(0), CAPTURE);
    writer.set_focus(at(0), true);
    let mut decoder = Decoder::new(Protocol::WootingV2);
    // The window thread's reports between the keyboard's: the gate closes with the focus and
    // with the typing guard, which erases depth samples, and opens again.
    let mut run = |from: u32, to: u32| {
        for t in from..to {
            step(&mut writer, t);
            assert!(depth.report(at(t), &mut decoder, 0, &report(t)));
        }
    };
    run(0, 4000);
    let ((), allocations) = count_allocations(|| run(4000, 4000 + STEPS));
    assert_eq!(allocations, 0);
    let stats = reader.stats();
    assert!(stats.depth_samples > u64::from(STEPS) / 2, "{stats:?}");
    assert!(stats.guard_trips >= 3 && stats.depth_lost_early == 0, "{stats:?}");
}

#[test]
fn pushing_reports_into_the_log_allocates_nothing() {
    let (mut writer, reader) = InputLog::start(at(0), TimeSpan::from_secs(120));
    writer.set_capture(at(0), CAPTURE);
    writer.set_focus(at(0), true);
    for t in 0..4000 {
        step(&mut writer, t);
    }
    let ((), allocations) = count_allocations(|| {
        for t in 4000..4000 + STEPS {
            step(&mut writer, t);
        }
    });
    assert_eq!(allocations, 0);
    let stats = reader.stats();
    assert!(stats.mouse_samples > u64::from(STEPS), "{stats:?}");
    assert!(stats.key_samples > 20 && stats.guard_trips >= 3, "{stats:?}");
}

#[test]
fn copying_a_clips_input_into_a_track_that_has_grown_allocates_nothing() {
    let (mut writer, mut depth, reader) =
        InputLog::start_with_depth(at(0), TimeSpan::from_secs(120));
    writer.set_capture(at(0), CAPTURE);
    writer.set_focus(at(0), true);
    let mut decoder = Decoder::new(Protocol::WootingV2);
    for t in 0..STEPS {
        step(&mut writer, t);
        depth.report(at(t), &mut decoder, 0, &report(t));
    }
    let mut track = Track::default();
    reader.copy(at(0), at(0), at(STEPS), &mut track);
    let samples = track.mouse.len();
    let ((), allocations) = count_allocations(|| {
        for _ in 0..100 {
            reader.copy(at(0), at(0), at(STEPS), &mut track);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(track.mouse.len(), samples);
    assert!(track.depth_recorded && !track.depth.is_empty());
}
