//! RS-ENG-02 and PL-03: what the window thread does for every Raw Input report, for every drain
//! of its queue and at every foreground poll allocates nothing once the input log is made, and
//! neither does what the `bsp-analog` thread does for the reports of a keyboard with analog keys
//! once its handle is open. Each test warms its path up, then runs 10 000 milliseconds of input
//! under the counting allocator.

use std::sync::Arc;
use std::time::Duration;

use bsp_input::analog::HidId;
use bsp_input::synthetic::wooting_report;
use bsp_input::{Capture, InputLog};
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{ManualClock, WallTime};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_recorder::input::analog::{
    Asked, Collection, HidApi, OpenError, Parts, Reader, Reports, Wait,
};
use bsp_recorder::input::{Front, InputCapture, RawBatch, RawKey, RawMouse, RawReport};
use bsp_testkit::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const STEPS: i64 = 10_000;

/// What a session with the default settings records.
fn recorded() -> Capture {
    Capture::of(&RecordingSettings::default())
}

fn at_us(us: i64) -> Timestamp {
    Timestamp::from_hns(1_000_000_000 + us * 10)
}

fn key(make_code: u16, vkey: u16, down: bool) -> RawKey {
    RawKey { make_code, flags: u16::from(!down), vkey, has_device: true }
}

/// What millisecond `t` of a fight brings beside the mouse's movement: at times a click, a key
/// change, a held key's repeat, and a typed line that trips the typing guard.
fn extra(t: i64) -> Option<RawReport> {
    let button = |button_flags| RawReport::Mouse(RawMouse { button_flags, ..RawMouse::default() });
    let pressed = |make_code, vkey, down| RawReport::Key(key(make_code, vkey, down));
    let fight = match t % 1000 {
        100 => Some(button(0x0001)),
        180 => Some(button(0x0002)),
        300 | 333 | 366 => Some(pressed(0x11, 0x57, true)),
        600 => Some(pressed(0x11, 0x57, false)),
        _ => None,
    };
    // Enter, a letter outside the capture set, Enter: the guard erases and marks.
    let typed = match t % 4000 {
        2000 | 2400 => Some(pressed(0x1C, 0x0D, true)),
        2010 | 2410 => Some(pressed(0x1C, 0x0D, false)),
        2200 => Some(pressed(0x26, 0x4C, true)),
        2250 => Some(pressed(0x26, 0x4C, false)),
        _ => None,
    };
    fight.or(typed)
}

/// The process of the recorded game.
const GAME: u32 = 40;

fn front() -> Arc<Front> {
    // Its clock stands: no look comes too late.
    let clock = ManualClock::new(Timestamp::default(), WallTime::default());
    let front = Front::new(Arc::new(clock), Box::new(|| Some(GAME)));
    front.follow(GAME);
    Arc::new(front)
}

/// The switch to another window and back, and the poll every 100 ms, at millisecond `t`.
fn poll(capture: &mut InputCapture, t: i64, in_front: &mut bool) {
    match t % 4000 {
        3500 => *in_front = false,
        3600 => *in_front = true,
        _ => {}
    }
    if t % 100 == 0 {
        let ended =
            capture.keep(at_us(t * 1000), recorded(), in_front.then_some(GAME), || Duration::ZERO);
        assert_eq!(ended, None, "the session runs on");
        capture.emptied(at_us(t * 1000));
    }
}

/// The movement of an 8 kHz mouse.
const MOVE: RawMouse =
    RawMouse { flags: 0, button_flags: 0, button_data: 0, last_x: 3, last_y: -2 };

/// One millisecond of a fight on an 8 kHz mouse whose reports come as messages: eight
/// movements, what [`extra`] brings, and the [`poll`].
fn step(capture: &mut InputCapture, t: i64, in_front: &mut bool) {
    for report in 0..8 {
        capture.mouse(at_us(t * 1000 + report * 125), MOVE);
    }
    match extra(t) {
        Some(RawReport::Mouse(raw)) => capture.mouse(at_us(t * 1000), raw),
        Some(RawReport::Key(raw)) => capture.key(at_us(t * 1000), raw),
        None => {}
    }
    poll(capture, t, in_front);
}

/// The same fight, two milliseconds of it, read from the queue in one drain at their end.
fn drain(capture: &mut InputCapture, batch: &mut RawBatch, t: i64, in_front: &mut bool) {
    batch.clear();
    for ms in t..t + 2 {
        for _ in 0..8 {
            assert!(batch.push(RawReport::Mouse(MOVE)));
        }
        if let Some(report) = extra(ms) {
            assert!(batch.push(report));
        }
    }
    let mut heard = 0;
    capture.drained(at_us((t + 2) * 1000), (batch.reports(), false), |_, _| heard += 1);
    assert_eq!(heard, batch.reports().len());
    poll(capture, t + 2, in_front);
}

#[test]
fn the_window_threads_work_for_a_report_and_a_poll_allocates_nothing() {
    let (writer, reader) = InputLog::start(at_us(0), TimeSpan::from_secs(120));
    let mut capture = InputCapture::new(writer, reader.clone(), front());
    let mut in_front = true;
    for t in 0..4000 {
        step(&mut capture, t, &mut in_front);
    }
    let ((), allocations) = count_allocations(|| {
        for t in 4000..4000 + STEPS {
            step(&mut capture, t, &mut in_front);
        }
    });
    assert_eq!(allocations, 0);
    let end = at_us((4000 + STEPS) * 1000);
    let (summary, allocations) =
        count_allocations(|| capture.keep(end, Capture::OFF, None, || Duration::ZERO));
    assert_eq!(allocations, 0, "ending a session allocates nothing either");
    let summary = summary.unwrap();
    assert!(summary.reports > 100_000, "{summary:?}");
    assert!(summary.log.mouse_samples > 13_000, "{summary:?}");
    assert!(summary.log.key_samples > 20 && summary.log.guard_trips >= 3, "{summary:?}");
    assert_eq!(reader.stats().saturated_bins, 0);
}

#[test]
fn the_window_threads_drain_of_its_queue_allocates_nothing() {
    let (writer, reader) = InputLog::start(at_us(0), TimeSpan::from_secs(120));
    let mut capture = InputCapture::new(writer, reader.clone(), front());
    let mut batch = RawBatch::new(64);
    let mut in_front = true;
    poll(&mut capture, 0, &mut in_front);
    for t in (0..4000).step_by(2) {
        drain(&mut capture, &mut batch, t, &mut in_front);
    }
    let ((), allocations) = count_allocations(|| {
        for t in (4000..4000 + STEPS).step_by(2) {
            drain(&mut capture, &mut batch, t, &mut in_front);
        }
    });
    assert_eq!(allocations, 0);
    let end = at_us((4002 + STEPS) * 1000);
    let summary = capture.keep(end, Capture::OFF, None, || Duration::ZERO).unwrap();
    assert!(summary.reports > 100_000 && summary.drain.by_message == 0, "{summary:?}");
    assert!(summary.drain.drains > 6_000 && summary.drain.largest == 17, "{summary:?}");
    assert!(summary.log.mouse_samples > 13_000, "{summary:?}");
    assert!(summary.log.key_samples > 20 && summary.log.guard_trips >= 3, "{summary:?}");
    assert_eq!(reader.stats().saturated_bins, 0);
}

/// A keyboard that has sixteen reports every time it is waited for, 2 ms after the last wait:
/// the reports of an 8 kHz board with W riding down and up, made before the test counts.
struct RidingKeyboard {
    reports: Vec<Vec<u8>>,
    next: usize,
    clock: ManualClock,
}

impl HidApi for RidingKeyboard {
    type Device = ();

    fn collections(&mut self, _wanted: &dyn Fn(HidId) -> bool) -> Vec<Collection> {
        vec![Collection {
            path: "wooting".to_owned(),
            id: HidId { vendor: 0x31E3, product: 0x1310, usage_page: 0xFF53, usage: 1 },
            name: "Wooting 80HE".to_owned(),
            input_reports: vec![0],
            report_len: 32,
        }]
    }

    fn open(&mut self, _collection: &Collection) -> Result<(), OpenError> {
        Ok(())
    }

    fn wait(&mut self, open: Option<(&mut (), &mut Reports)>) -> Wait {
        let Some(((), reports)) = open else { return Wait::Woken };
        reports.clear();
        self.clock.advance(TimeSpan::from_millis(2));
        for _ in 0..16 {
            self.next = (self.next + 1) % self.reports.len();
            assert!(reports.push(self.reports.get(self.next).map_or(&[][..], Vec::as_slice)));
        }
        reports.complete();
        Wait::Reports
    }
}

#[test]
fn the_analog_threads_work_for_a_report_allocates_nothing() {
    let clock = ManualClock::new(at_us(0), WallTime::from_unix_millis(1_794_000_000_000));
    let (mut writer, depth, log) = InputLog::start_with_depth(at_us(0), TimeSpan::from_secs(120));
    writer.set_capture(at_us(0), recorded());
    writer.set_focus(at_us(0), true);
    // W (usage 0x1A) between a tenth and nine tenths of its travel, and at rest in between.
    let reports = (0..400_u16).map(|step| {
        let ride = if step < 200 { step } else { 400 - step };
        let keys = [(0x1A, 100 + ride * 4), (0x04, 300)];
        let mut bytes = vec![0];
        bytes.extend(wooting_report(if step == 0 { &keys[1..] } else { &keys[..] }));
        bytes
    });
    let api = RidingKeyboard { reports: reports.collect(), next: 0, clock: clock.clone() };
    let asked = Arc::new(Asked::default());
    let parts = Parts {
        clock: Arc::new(clock),
        depth,
        log: log.clone(),
        front: front(),
        asked: Arc::clone(&asked),
        tell: Box::new(|_| true),
        ended: Box::new(|_| {}),
        thread_cpu: Box::new(|| Duration::ZERO),
    };
    let mut reader = Reader::new(api, parts);
    // The session starts: the reader finds the keyboard and opens it.
    asked.record(true);
    assert!(reader.turn().is_continue());
    let mut run = |waits: i64| {
        for _ in 0..waits {
            assert!(reader.turn().is_continue());
        }
    };
    run(4000 / 2);
    let before = log.stats().depth_samples;
    let ((), allocations) = count_allocations(|| run(STEPS / 2));
    assert_eq!(allocations, 0);
    let samples = log.stats().depth_samples - before;
    let steps = u64::try_from(STEPS).unwrap();
    assert!(samples > steps / 2 && samples <= steps + 1, "{samples} depth samples");
}
