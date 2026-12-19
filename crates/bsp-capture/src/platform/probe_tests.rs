use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use bsp_model::time::{Clock, QpcClock};
use bsp_model::units::FrameRate;
use bsp_testkit::Watchdog;
use bsp_testkit::pattern::PatternWindow;
use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

use super::WgcProbe;
use crate::evidence::rule::{BUCKETS, MIN_ARRIVALS};
use crate::evidence::{CadenceProbe, Probed};
use crate::platform::desktop::window_of;

/// The arrivals the parity test asks for at 60 fps (our own number: half of 30 per bucket).
const PARITY_ARRIVALS: u32 = 25;
/// The longest a start may take on the scan (our own budget).
const START_US: i64 = 5_000;

impl WgcProbe {
    /// Waits for the probe's result (the test drives the scans' polls itself).
    fn wait(&mut self) -> Probed {
        let Some(running) = self.running.take() else { return Probed::Failed };
        match running.result.recv_timeout(Duration::from_secs(10)) {
            Ok(probed) => probed,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Probed::Failed,
        }
    }
}

/// One probe of `hwnd`: its buckets and the microseconds `start` took on the caller's thread.
fn probe(probe: &mut WgcProbe, hwnd: isize) -> ([u32; BUCKETS], i64) {
    let before = QpcClock.now();
    assert!(probe.start(hwnd), "the probe starts");
    let start_us = QpcClock.now().since(before).as_hns() / 10;
    assert_eq!(probe.collect(), Probed::Running, "it runs on its own thread");
    match probe.wait() {
        Probed::Counted(buckets) => (buckets, start_us),
        other => panic!("the probe ran to its end: {other:?}"),
    }
}

/// The probe on this process's own pattern windows (rule `testing`, Platform FFI): a
/// window presenting at 60 fps fills every bucket on WARP and on a hardware device alike; one at
/// 5 fps fails G3 on both; a minimised one gives no arrival; `start` returns within the scan's
/// budget. Prints the numbers of each side for the report.
#[test]
#[ignore = "gpu: opens pattern windows and counts their frames through Windows.Graphics.Capture"]
fn warp_counts_the_arrivals_a_hardware_device_counts_and_start_returns_at_once() {
    let _watchdog = Watchdog::new("cadence probe parity", Duration::from_secs(90));
    let fast = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let slow = PatternWindow::open((640, 360), FrameRate::fps(5)).unwrap();
    for (side, mut probe_on) in
        [("warp", WgcProbe::default()), ("hardware", WgcProbe::on_hardware())]
    {
        let (buckets, start_us) = probe(&mut probe_on, fast.hwnd());
        println!("{side}: 60 fps {buckets:?}, start {start_us} us");
        assert!(buckets.iter().all(|&n| n >= PARITY_ARRIVALS), "{side} 60 fps: {buckets:?}");
        assert!(start_us < START_US, "{side}: start took {start_us} us");
        let (buckets, _) = probe(&mut probe_on, slow.hwnd());
        println!("{side}: 5 fps {buckets:?}");
        assert!(buckets.iter().any(|&n| n < MIN_ARRIVALS), "{side} 5 fps: {buckets:?}");
    }
    // SAFETY: the window is this test's own; minimising it is a plain call.
    let _was_visible = unsafe { ShowWindow(window_of(fast.hwnd()), SW_MINIMIZE) };
    let (buckets, _) = probe(&mut WgcProbe::default(), fast.hwnd());
    println!("warp: minimised {buckets:?}");
    assert!(buckets.iter().all(|&n| n < MIN_ARRIVALS), "minimised: {buckets:?}");
    let hwnd = slow.hwnd();
    slow.close().unwrap();
    fast.close().unwrap();
    let mut gone = WgcProbe::default();
    assert!(gone.start(hwnd), "start spawns the thread whatever the window");
    assert_eq!(gone.wait(), Probed::Failed, "a gone window gives no count");
}
