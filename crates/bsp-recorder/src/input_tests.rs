//! The capture with made-up Raw Input fields: what a report's numbers become in the log, which
//! key reports leave a sample, how the reports of a drain are stamped, and what a session's
//! summary counts.

use bsp_input::{InputLog, KeyState, Track};
use bsp_model::clip::overlay::{KeyPos, KeySet};
use bsp_model::settings::RecordingSettings;

use super::*;

/// `RI_KEY_BREAK` and `RI_KEY_E0` of a `RAWKEYBOARD`'s `Flags`.
const BREAK: u16 = 0x01;
const E0: u16 = 0x02;
/// The scan codes and virtual keys of W, L (outside the default capture set), D, the left Shift
/// and Enter.
const W: (u16, u16) = (0x11, 0x57);
const L: (u16, u16) = (0x26, 0x4C);
const D: (u16, u16) = (0x20, 0x44);
const SHIFT: (u16, u16) = (0x2A, 0x10);
const ENTER: (u16, u16) = (0x1C, 0x0D);

/// What a session with the default settings records.
fn recorded() -> Capture {
    Capture::of(&RecordingSettings::default())
}

/// The stamp `us` microseconds after the log's start.
fn at_us(us: i64) -> Timestamp {
    Timestamp::from_hns(1_000_000_000 + us * 10)
}

fn at(ms: i64) -> Timestamp {
    at_us(ms * 1000)
}

/// The process of the recorded game, and of another program.
const GAME: u32 = 40;
const CHAT: u32 = 41;

/// A capture over a two-minute log that records with the game in front from `at(0)`.
fn recording() -> (InputCapture, LogReader) {
    let (capture, reader, _) = watched();
    (capture, reader)
}

/// [`recording`] and what its capture sees in front.
fn watched() -> (InputCapture, LogReader, Shown) {
    let (writer, reader) = InputLog::start(at(0), TimeSpan::from_secs(120));
    let (shown, front) = Shown::new(GAME);
    shown.at(at(-1));
    let mut capture = InputCapture::new(writer, reader.clone(), front);
    assert_eq!(poll(&mut capture, 0, recorded(), Some(GAME)), None);
    (capture, reader, shown)
}

/// The window's poll at `ms`: what is recorded and which game is in front, and no report waits.
fn poll(
    capture: &mut InputCapture,
    ms: i64,
    recorded: Capture,
    front: Option<u32>,
) -> Option<SessionSummary> {
    let ended = capture.keep(at(ms), recorded, front, || Duration::ZERO);
    capture.emptied(at(ms));
    ended
}

fn moved(dx: i32, dy: i32) -> RawMouse {
    RawMouse { last_x: dx, last_y: dy, ..RawMouse::default() }
}

fn key((make_code, vkey): (u16, u16), down: bool) -> RawKey {
    RawKey { make_code, flags: if down { 0 } else { BREAK }, vkey, has_device: true }
}

/// The log's input of the first `ms` milliseconds.
fn track(reader: &LogReader, ms: i64) -> Track {
    let mut track = Track::default();
    reader.copy(at(0), at(0), at(ms), &mut track);
    track
}

/// The key samples as time, key and state.
fn keys(track: &Track) -> Vec<(u32, KeyPos, KeyState)> {
    track.keys.iter().map(|sample| (sample.t_ms, sample.key, sample.state)).collect()
}

/// One second of movement at `rate` reports a second, one count right and two up each; the
/// summary of the session, ended at `at(1100)`.
fn one_second_at(rate: i64) -> (SessionSummary, Track) {
    let (mut capture, reader) = recording();
    for report in 0..rate {
        capture.mouse(at_us(report * 1_000_000 / rate), moved(1, -2));
    }
    let summary = capture.keep(at(1100), Capture::OFF, None, || Duration::from_millis(11));
    (summary.unwrap(), track(&reader, 1100))
}

#[test]
fn a_mouse_at_one_and_at_eight_kilohertz_fills_the_same_thousand_bins_with_its_exact_sum() {
    for (rate, bucket) in [(1000, 3), (8000, 0)] {
        let (summary, track) = one_second_at(rate);
        assert_eq!(track.mouse.len(), 1000, "{rate} Hz: one bin per millisecond");
        let sum = track
            .mouse
            .iter()
            .fold((0, 0), |(x, y), sample| (x + i64::from(sample.dx), y + i64::from(sample.dy)));
        assert_eq!(sum, (rate, -2 * rate), "{rate} Hz: no count is lost");
        assert_eq!(summary.reports, u64::try_from(rate).unwrap());
        assert_eq!(summary.log.mouse_samples, 1000);
        let mut gaps = [0; GAP_BUCKETS];
        gaps[bucket] = summary.reports - 1;
        assert_eq!(summary.gaps, gaps, "{rate} Hz: every gap in the rate's own bucket");
        assert_eq!(summary.span, TimeSpan::from_millis(1100));
        assert_eq!(summary.in_front, TimeSpan::from_millis(1100));
        assert_eq!(summary.cpu, Duration::from_millis(11));
        assert_eq!(summary.cpu_share(), 100, "11 ms of 1.1 s are 1.00 %");
    }
}

#[test]
fn buttons_the_wheel_and_an_absolute_report_come_from_the_raw_fields() {
    let (mut capture, reader) = recording();
    // Left down (0x0001) with a movement, then a wheel notch back (0x0400, -120), then left up.
    capture.mouse(at(10), RawMouse { button_flags: 0x0001, ..moved(4, 0) });
    let back = (-120i16).cast_unsigned();
    capture.mouse(at(20), RawMouse { button_flags: 0x0400, button_data: back, ..moved(0, 0) });
    capture.mouse(at(30), RawMouse { button_flags: 0x0002, ..moved(0, 0) });
    // MOUSE_MOVE_ABSOLUTE (a tablet, a remote desktop): a position, not a movement.
    capture.mouse(at(40), RawMouse { flags: 0x01, ..moved(30_000, 30_000) });
    let summary = poll(&mut capture, 100, Capture::OFF, None).unwrap();
    let track = track(&reader, 100);
    let seen: Vec<_> =
        track.mouse.iter().map(|s| (s.t_ms, s.dx, s.buttons.bits(), s.wheel)).collect();
    assert_eq!(seen, [(10, 4, 1, 0), (20, 0, 1, -1), (30, 0, 0, 0)]);
    assert_eq!(summary.log.absolute_skipped, 1);
}

#[test]
fn a_held_keys_repeats_the_fake_shift_and_a_report_without_a_device_make_no_sample() {
    let (mut capture, reader) = recording();
    capture.key(at(10), key(W, true));
    for repeat in 0..20 {
        capture.key(at(260 + repeat * 33), key(W, true));
    }
    // The fake Shift Num Lock wraps around a navigation key, and Windows' filler virtual key.
    capture.key(at(300), RawKey { make_code: 0x2A, flags: E0, vkey: 0x10, has_device: true });
    capture
        .key(at(301), RawKey { make_code: 0x2A, flags: E0 | BREAK, vkey: 0xFF, has_device: true });
    // Injected input and AltGr's extra Ctrl come without a device.
    capture.key(at(310), RawKey { has_device: false, ..key((0x1D, 0x11), true) });
    capture.key(at(950), key(W, false));
    capture.key(at(960), key(W, false));
    let seen = keys(&track(&reader, 1000));
    assert_eq!(seen, [(10, KeyPos::W, KeyState::Down), (950, KeyPos::W, KeyState::Up)]);
}

#[test]
fn a_key_outside_the_capture_set_and_a_typed_line_leave_no_sample() {
    let (mut capture, reader) = recording();
    // One key outside the set, far from any other: dropped, and the guard stays quiet.
    capture.key(at(100), key(L, true));
    capture.key(at(180), key(L, false));
    capture.key(at(5000), key(W, true));
    capture.key(at(5200), key(W, false));
    // Chat: Enter, "wl" typed with a key of the set and one outside it, Enter.
    capture.key(at(9000), key(ENTER, true));
    capture.key(at(9050), key(ENTER, false));
    for (ms, which) in [(9300, W), (9500, L)] {
        capture.key(at(ms), key(which, true));
        capture.key(at(ms + 60), key(which, false));
    }
    capture.key(at(9800), key(ENTER, true));
    capture.key(at(9850), key(ENTER, false));
    let summary = poll(&mut capture, 20_000, Capture::OFF, None).unwrap();
    let seen = keys(&track(&reader, 20_000));
    let presses: Vec<_> = seen
        .iter()
        .filter(|(_, _, state)| matches!(state, KeyState::Down | KeyState::Up))
        .collect();
    assert_eq!(
        presses,
        [&(5000, KeyPos::W, KeyState::Down), &(5200, KeyPos::W, KeyState::Up)],
        "the W before the chat stays; nothing typed is stored: {seen:?}"
    );
    assert!(seen.iter().all(|(_, key, _)| *key != KeyPos::new(L.0, false)), "{seen:?}");
    let marks = |state| seen.iter().filter(|(_, _, s)| *s == state).count();
    assert_eq!(marks(KeyState::GuardStart), marks(KeyState::GuardEnd), "{seen:?}");
    assert!(summary.log.guard_trips >= 1, "{summary:?}");
}

#[test]
fn nothing_is_kept_or_counted_without_a_session_or_with_the_game_behind() {
    let (writer, reader) = InputLog::start(at(0), TimeSpan::from_secs(120));
    let mut capture = InputCapture::new(writer, reader.clone(), Shown::new(GAME).1);
    // No session: the mouse is registered for a binding only.
    capture.mouse(at(5), moved(7, 7));
    capture.key(at(6), key(W, true));
    assert_eq!(poll(&mut capture, 10, Capture::OFF, Some(GAME)), None, "no session");
    // A session with the game behind another window.
    assert_eq!(poll(&mut capture, 20, recorded(), None), None);
    capture.mouse(at(30), moved(7, 7));
    capture.key(at(31), key(W, true));
    // In front for 100 ms: one report, one key; the key is released when the game leaves.
    assert_eq!(poll(&mut capture, 100, recorded(), Some(GAME)), None);
    capture.mouse(at(110), moved(1, 1));
    capture.key(at(120), key(W, true));
    assert_eq!(poll(&mut capture, 200, recorded(), None), None);
    capture.mouse(at(210), moved(9, 9));
    let summary = poll(&mut capture, 1000, Capture::OFF, None).unwrap();
    let track = track(&reader, 1000);
    let moves: Vec<_> = track.mouse.iter().map(|s| (s.t_ms, s.dx, s.dy)).collect();
    assert_eq!(moves, [(110, 1, 1)]);
    assert_eq!(keys(&track), [(120, KeyPos::W, KeyState::Down), (200, KeyPos::W, KeyState::Up)]);
    assert_eq!((summary.reports, summary.in_front), (1, TimeSpan::from_millis(100)));
    assert_eq!(summary.span, TimeSpan::from_millis(980));
    // The mouse alone: a session whose capture set is empty stores no key.
    let mouse_only = Capture { keys: KeySet::EMPTY, ..recorded() };
    assert_eq!(poll(&mut capture, 2000, mouse_only, Some(GAME)), None);
    capture.key(at(2010), key(W, true));
    capture.mouse(at(2020), moved(2, 0));
    let summary = poll(&mut capture, 2100, Capture::OFF, None).unwrap();
    assert_eq!((summary.log.mouse_samples, summary.log.key_samples), (1, 0));
}

/// `reports` reach `capture` at `ms`, in one read of the queue that leaves none or, not `drains`,
/// each as a message of its own.
fn bring(capture: &mut InputCapture, drains: bool, ms: i64, reports: &[RawReport]) {
    if drains {
        capture.drained(at(ms), (reports, false), |_, _| {});
        return;
    }
    for report in reports {
        match *report {
            RawReport::Mouse(raw) => capture.mouse(at(ms), raw),
            RawReport::Key(raw) => capture.key(at(ms), raw),
        }
    }
}

/// Regression: between two polls of the foreground, what the user typed into another program
/// went into the track, and a key held at the switch stayed down in it.
#[test]
fn nothing_typed_into_another_program_is_kept_whenever_the_poll_comes() {
    for drains in [false, true] {
        let (mut capture, reader, shown) = watched();
        let bring = |capture: &mut InputCapture, ms: i64, reports: &[RawReport]| {
            shown.at(at(ms));
            bring(capture, drains, ms, reports);
        };
        let (typed, moves) = (|which, down| RawReport::Key(key(which, down)), moved(9, 0));
        bring(&mut capture, 10, &[typed(SHIFT, true), typed(W, true)]);
        shown.switch_to(CHAT);
        bring(&mut capture, 20, &[typed(W, false), typed(D, true), RawReport::Mouse(moves)]);
        // Back in the game before a poll saw the switch. What the look that sees it finds may have
        // been typed before, and so may what comes until the queue was empty once more.
        shown.switch_to(GAME);
        bring(&mut capture, 40, &[typed(D, false), RawReport::Mouse(moves)]);
        bring(&mut capture, 42, &[typed(D, true), RawReport::Mouse(moves)]);
        // A read opens the gate; without the drain the poll does.
        let kept = if drains { 44 } else { 110 };
        if !drains {
            assert_eq!(poll(&mut capture, 100, recorded(), Some(GAME)), None);
        }
        bring(&mut capture, kept, &[typed(D, true)]);
        shown.switch_to(CHAT);
        let summary = poll(&mut capture, 200, Capture::OFF, None).unwrap();

        let track = track(&reader, 300);
        let keys: Vec<_> = keys(&track).into_iter().map(|(_, key, state)| (key, state)).collect();
        let (shift, w, d) = (KeyPos::new(SHIFT.0, false), KeyPos::W, KeyPos::new(D.0, false));
        let (down, up) = (KeyState::Down, KeyState::Up);
        let held = [(shift, down), (w, down), (w, up), (shift, up), (d, down), (d, up)];
        assert_eq!(keys, held, "drains: {drains}");
        assert_eq!(track.mouse, []);
        assert_eq!(track.keys[2].t_ms, 20, "released with the first report from elsewhere");
        let since = if drains { 42 } else { 100 };
        let in_front = TimeSpan::from_millis(20 + 200 - since);
        assert_eq!(summary.in_front, in_front, "drains: {drains}");
    }
}

/// Regression: a window thread that stood still while the user typed into another program and came
/// back saw the game and kept everything. It keeps what waited only when nobody can have been
/// away since its last look.
#[test]
fn what_waited_longer_than_a_visit_elsewhere_is_dropped_though_the_game_is_in_front() {
    for (drains, stood_ms, is_kept) in
        [(true, 250, true), (true, 251, false), (false, 250, true), (false, 251, false)]
    {
        let (mut capture, reader, shown) = watched();
        let typed = |which, down| RawReport::Key(key(which, down));
        shown.at(at(100));
        assert_eq!(poll(&mut capture, 100, recorded(), Some(GAME)), None);
        bring(&mut capture, drains, 100, &[typed(W, true)]);
        let late = 100 + stood_ms;
        shown.at(at(late));
        bring(&mut capture, drains, late, &[typed(D, true), typed(D, false)]);
        let track = track(&reader, 1000);
        let (w, d) = (KeyPos::W, KeyPos::new(D.0, false));
        let seen: Vec<_> = keys(&track).iter().map(|(_, key, state)| (*key, *state)).collect();
        let (down, up) = (KeyState::Down, KeyState::Up);
        let expected: &[_] =
            if is_kept { &[(w, down), (d, down), (d, up)] } else { &[(w, down), (w, up)] };
        assert_eq!(seen, expected, "drains: {drains}, after {stood_ms} ms");
    }
}

/// A read that left reports in the queue says nothing about when those came.
#[test]
fn reports_a_read_left_behind_are_judged_by_the_time_before_it() {
    let (mut capture, reader, shown) = watched();
    let typed = |which| RawReport::Key(key(which, true));
    // The thread stood still; the poll that ran in between is the other thread's looks.
    let front = Arc::clone(&capture.front);
    shown.switch_to(CHAT);
    shown.at(at(100));
    assert!(!front.is_game_since(at(0)));
    shown.switch_to(GAME);
    shown.at(at(200));
    assert!(!front.is_game_since(at(0)));
    shown.at(at(300));
    capture.drained(at(300), (&[typed(D)], true), |_, _| {});
    capture.drained(at(300), (&[typed(D)], false), |_, _| {});
    assert_eq!(track(&reader, 1000).keys, []);
    shown.at(at(302));
    capture.drained(at(302), (&[typed(W)], false), |_, _| {});
    assert_eq!(keys(&track(&reader, 1000)), [(302, KeyPos::W, KeyState::Down)]);
}

/// The timer rests once nothing moved for 16 ms, and never under a mouse of 125 Hz, whose reports
/// are 8 ms apart: resting between two of them would cost more wake-ups than it saves.
#[test]
fn the_drain_rests_only_after_a_pause_longer_than_a_slow_mouses() {
    let mut rest = Rest::default();
    for drain in 0..1000 {
        assert!(!rest.drained(usize::from(drain % 4 == 0)), "drain {drain}");
    }
    assert!(!rest.drained(1));
    assert_eq!((1..100).find(|_| rest.drained(0)), Some(8));
    rest.over();
    assert!(!rest.drained(0), "the timer runs for a while again");
}

/// The first reports after a rest came with the wake-up, not some time in the pause.
#[test]
fn a_drain_after_a_rest_stamps_its_reports_from_the_wake_up_on() {
    let (mut capture, _reader) = recording();
    capture.drained(at(12), (&[], false), |_, _| {});
    capture.woke(at(5_000));
    let mut heard = Vec::new();
    let reports = [RawReport::Mouse(moved(1, 0)); 2];
    capture.drained(at(5_002), (&reports, false), |at, _| heard.push(at));
    assert_eq!(heard, [at(5_001), at(5_002)]);
    let summary = poll(&mut capture, 6_000, Capture::OFF, None).unwrap();
    assert_eq!(summary.drain.rests, 1);
}

/// The reports one read of the queue brought are stamped evenly over the time since the
/// read before, in their order, the last one at the read itself; the sums stay exact.
#[test]
fn a_drain_stamps_its_reports_evenly_over_the_time_since_the_drain_before() {
    let (mut capture, reader) = recording();
    let mut heard = Vec::new();
    let mut drain = |capture: &mut InputCapture, ms: i64, reports: &[RawReport]| {
        capture.drained(at(ms), (reports, false), |at, _| heard.push(at));
    };
    let mouse = |dx| RawReport::Mouse(moved(dx, 0));
    // A read that brought nothing lets the time pass; one report alone is stamped at its read.
    drain(&mut capture, 10, &[]);
    drain(&mut capture, 12, &[mouse(5)]);
    // Four reports of the next 2 ms, W going down with the third: 12.5, 13, 13.5 and 14 ms.
    drain(&mut capture, 14, &[mouse(1), mouse(1), RawReport::Key(key(W, true)), mouse(1)]);
    // A read that came late spreads its reports over the longer time: one per millisecond.
    drain(&mut capture, 22, &[mouse(2); 8]);
    // A report that came as a message, and a poll: the next read's stamps start after both.
    capture.mouse(at(30), moved(7, 0));
    assert_eq!(poll(&mut capture, 50, recorded(), Some(GAME)), None);
    drain(&mut capture, 51, &[mouse(3), mouse(3)]);
    capture.woke_for_nothing();
    let stamps = [12_000, 12_500, 13_000, 13_500, 14_000];
    let late = (15..=22).map(|ms| ms * 1000);
    let stamps: Vec<_> =
        stamps.into_iter().chain(late).chain([50_500, 51_000]).map(at_us).collect();
    assert_eq!(heard, stamps);

    let summary = poll(&mut capture, 100, Capture::OFF, None).unwrap();
    let track = track(&reader, 200);
    let moves: Vec<_> = track.mouse.iter().map(|s| (s.t_ms, s.dx)).collect();
    let late = (15..=22).map(|ms| (ms, 2));
    let bins =
        [(12, 6), (13, 1), (14, 1)].into_iter().chain(late).chain([(30, 7), (50, 3), (51, 3)]);
    assert_eq!(moves, bins.collect::<Vec<_>>(), "every count in the bin of its stamp");
    assert_eq!(keys(&track), [(13, KeyPos::W, KeyState::Down), (100, KeyPos::W, KeyState::Up)]);
    assert_eq!(summary.reports, 15);
    let drains = DrainStats { drains: 5, rests: 0, largest: 8, by_message: 1, idle_wakes: 1 };
    assert_eq!(summary.drain, drains);
    // 500 µs twice, 1 ms nine times, 8 ms, 20.5 ms and 500 µs.
    assert_eq!(summary.gaps, [0, 0, 3, 9, 0, 0, 1, 0, 1]);
    // Stamps never run backwards: a span that would start after its end is one moment.
    assert_eq!(spread(at(5), at(3), 0, 2), at(3));
    assert_eq!(spread(at(0), at(8), 3, 4), at(8), "the last report is at the read");
}
