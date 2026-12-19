use std::sync::Arc;
use std::sync::atomic::Ordering;

use bsp_model::units::FrameRate;

use super::fake::{Fake, Log, MONITOR, WINDOW, sink, starter, wanted};
use super::*;

/// One begin of the stages as `Live` does it: the kept device or a new one (the device is the
/// number of devices opened so far), then the capture.
fn begin(
    slot: &mut Option<Capture<Fake, u32>>,
    log: &Arc<Log>,
    wanted: &Wanted,
    device_lost: bool,
    devices: &mut u32,
) -> Result<u32, String> {
    let device = kept_device(slot, wanted, device_lost).unwrap_or_else(|| {
        *devices += 1;
        *devices
    });
    take(slot, device, wanted, sink, starter(log, wanted.options))?;
    Ok(device)
}

fn park(slot: &mut Option<Capture<Fake, u32>>) {
    slot.as_mut().expect("a capture").park();
}

fn target(slot: Option<&Capture<Fake, u32>>) -> CaptureTarget {
    slot.expect("a capture").session.target
}

/// Acceptance: 20 parks and resumes start one session and open one
/// device; the session hands frames on after each resume.
#[test]
fn twenty_parks_and_resumes_start_one_capture_session() {
    let (log, mut slot, mut devices) = (Arc::new(Log::default()), None, 0);
    let wanted = wanted(CaptureSource::GameWindow);
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    for _ in 0..20 {
        park(&mut slot);
        let kept = slot.as_ref().unwrap();
        assert!(kept.running().is_none() && !kept.session.sink, "parked without a sink");
        assert_eq!(begin(&mut slot, &log, &wanted, false, &mut devices), Ok(1), "the kept device");
        assert!(slot.as_ref().unwrap().running().is_some_and(|s| s.sink), "running again");
    }
    assert_eq!(log.counts(), (1, 20, 0));
    assert_eq!(devices, 1, "one device");
    slot.take().unwrap().stop();
    assert_eq!(log.counts().2, 1, "the run's end stops it");
}

#[test]
fn a_resume_the_kept_session_cannot_serve_starts_a_new_one_on_a_new_device() {
    let moved = Wanted { window: WINDOW + 1, ..wanted(CaptureSource::GameWindow) };
    let other_monitor = Wanted { monitor: MONITOR + 1, ..wanted(CaptureSource::Monitor) };
    let mut slower = wanted(CaptureSource::GameWindow);
    slower.options = CaptureOptions::for_rate(FrameRate::fps(30));
    // (case, the wanted capture at the resume, the device lost, the item closed)
    let cases = [
        ("device lost", wanted(CaptureSource::GameWindow), true, false),
        ("window closed", wanted(CaptureSource::GameWindow), false, true),
        ("retarget", moved, false, false),
        ("monitor capture now", wanted(CaptureSource::Monitor), false, false),
        ("another monitor", other_monitor, false, false),
        ("another rate", slower, false, false),
    ];
    for (case, at_resume, lost, closed) in cases {
        let (log, mut slot, mut devices) = (Arc::new(Log::default()), None, 0);
        let first = if case == "another monitor" {
            CaptureSource::Monitor
        } else {
            CaptureSource::GameWindow
        };
        begin(&mut slot, &log, &wanted(first), false, &mut devices).unwrap();
        park(&mut slot);
        slot.as_mut().unwrap().session.closed = closed;
        assert_eq!(begin(&mut slot, &log, &at_resume, lost, &mut devices), Ok(2), "{case}");
        assert_eq!(log.counts(), (2, 0, 1), "{case}");
    }
}

#[test]
fn the_cursor_switches_on_the_kept_session() {
    let (log, mut slot, mut devices) = (Arc::new(Log::default()), None, 0);
    let mut wanted = wanted(CaptureSource::GameWindow);
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    park(&mut slot);
    wanted.options.cursor = !wanted.options.cursor;
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    assert_eq!(log.counts(), (1, 1, 0));
    assert_eq!(slot.unwrap().session.options.cursor, wanted.options.cursor);
}

/// A window that cannot be captured falls back to its monitor, and that session is kept; each
/// resume tries the window first and moves to it once it can be captured (module doc, Target).
#[test]
fn the_monitor_fallback_of_a_window_is_kept_until_the_window_can_be_captured() {
    let (log, mut slot, mut devices) = (Arc::new(Log::default()), None, 0);
    let wanted = wanted(CaptureSource::GameWindow);
    log.refuse_window.store(true, Ordering::Relaxed);
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    assert_eq!(target(slot.as_ref()), CaptureTarget::Monitor(MONITOR));
    // The window still refuses: the kept monitor session resumes.
    park(&mut slot);
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    assert_eq!(target(slot.as_ref()), CaptureTarget::Monitor(MONITOR));
    assert_eq!((log.counts(), log.window_tries()), ((1, 1, 0), 2));
    // The window can be captured again: its session starts on the kept device, the monitor's
    // stops.
    log.refuse_window.store(false, Ordering::Relaxed);
    park(&mut slot);
    assert_eq!(begin(&mut slot, &log, &wanted, false, &mut devices), Ok(1), "the kept device");
    assert_eq!(target(slot.as_ref()), CaptureTarget::Window(WINDOW));
    assert_eq!((log.counts(), log.window_tries()), ((2, 1, 1), 3));
    // From then on the window's session is kept, with no further try.
    park(&mut slot);
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    assert_eq!((log.counts(), log.window_tries(), devices), ((2, 2, 1), 3, 1));
}

/// A kept session that refuses the resume stops, and a new one starts on the same device.
#[test]
fn a_kept_session_that_refuses_the_resume_is_replaced() {
    let (log, mut slot, mut devices) = (Arc::new(Log::default()), None, 0);
    let wanted = wanted(CaptureSource::GameWindow);
    begin(&mut slot, &log, &wanted, false, &mut devices).unwrap();
    park(&mut slot);
    log.refuse_resume.store(true, Ordering::Relaxed);
    assert_eq!(begin(&mut slot, &log, &wanted, false, &mut devices), Ok(1));
    assert_eq!(log.counts(), (2, 0, 1));
    assert!(slot.unwrap().running().is_some());
}
