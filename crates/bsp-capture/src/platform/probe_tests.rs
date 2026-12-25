use std::sync::mpsc::{self, Receiver};

use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::FrameRate;
use bsp_testkit::pattern::PatternWindow;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};

use super::{Counts, Heard, WgcProbe};
use crate::evidence::rule::{BUCKET_SPAN, BUCKETS, MIN_ARRIVALS};
use crate::evidence::{CadenceProbe, Probed};
use crate::platform::desktop::window_of;

/// The arrivals each side of the parity test counts.
const ARRIVALS: usize = 60;
/// The arrivals of the slow window that stand between a minimised window's start and its end.
const MEANWHILE: usize = 10;

/// Frames fall into the bucket of their stamp; one from before the start or after the last bucket
/// counts nowhere.
#[test]
fn an_arrival_counts_in_the_bucket_of_its_stamp() {
    let start = Timestamp::from_hns(1_000);
    let counts = Counts::new(start);
    let last = BUCKET_SPAN.mul(i64::try_from(BUCKETS).unwrap()) - TimeSpan::from_hns(1);
    for since in [
        TimeSpan::from_hns(-1),
        TimeSpan::ZERO,
        BUCKET_SPAN - TimeSpan::from_hns(1),
        BUCKET_SPAN,
        last,
        last + TimeSpan::from_hns(1),
    ] {
        counts.arrive(start + since);
    }
    assert_eq!(counts.read(), [2, 1, 0, 0, 0, 1]);
}

/// A running probe of `hwnd` on `driver` that counts until [`end`], and what it tells meanwhile;
/// its session is open. `start` left the device and the session to the probe's thread: it returned
/// while the count could not have ended.
fn counting(driver: D3D_DRIVER_TYPE, hwnd: isize) -> (WgcProbe, Receiver<Heard>) {
    let (tell, heard) = mpsc::channel();
    let mut probe = WgcProbe { driver, span: None, running: None, heard: Some(tell) };
    assert!(probe.start(hwnd), "the probe starts");
    assert_eq!(probe.collect(), Probed::Running, "it runs on its own thread");
    assert_eq!(heard.recv(), Ok(Heard::Open), "its session starts");
    (probe, heard)
}

/// Ends the count: the buckets.
fn end(mut probe: WgcProbe) -> [u32; BUCKETS] {
    probe.running.as_ref().unwrap().end.send(()).unwrap();
    match probe.wait() {
        Probed::Counted(buckets) => buckets,
        other => panic!("the probe ran to its end: {other:?}"),
    }
}

fn in_a_bucket(heard: &Heard) -> bool {
    matches!(heard, Heard::Arrival(index) if *index < BUCKETS)
}

/// The probe on this process's own pattern windows (rule `testing`, Platform FFI): the
/// frames of a window arrive on WARP as on a hardware device, each counted once; one at 5 fps
/// fails G3 on both; a minimised one gives no arrival while another window's go on; a window that
/// is gone gives no count. Prints the buckets of each side for the report.
#[test]
#[ignore = "gpu: opens pattern windows and counts their frames through Windows.Graphics.Capture"]
fn warp_counts_the_arrivals_of_a_window_as_a_hardware_device_does() {
    let fast = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let slow = PatternWindow::open((640, 360), FrameRate::fps(5)).unwrap();
    for (side, driver) in [("warp", D3D_DRIVER_TYPE_WARP), ("hardware", D3D_DRIVER_TYPE_HARDWARE)] {
        let (probe, heard) = counting(driver, fast.hwnd());
        let before_end = heard.iter().take(ARRIVALS).filter(in_a_bucket).count();
        let buckets = end(probe);
        // What arrived while the count ended is in the buckets or not.
        let at_most = before_end + heard.iter().filter(in_a_bucket).count();
        println!("{side}: 60 fps {buckets:?}");
        let counted = usize::try_from(buckets.iter().sum::<u32>()).unwrap();
        assert!((before_end..=at_most).contains(&counted), "{side}: {counted} of {at_most}");

        // The first frame stamped past the last bucket ends the count.
        let (probe, heard) = counting(driver, slow.hwnd());
        assert!(heard.iter().any(|heard| !in_a_bucket(&heard)), "{side}: the slow window's frames");
        let buckets = end(probe);
        println!("{side}: 5 fps {buckets:?}");
        assert!(buckets.iter().any(|&n| n < MIN_ARRIVALS), "{side} 5 fps: {buckets:?}");
    }
    // SAFETY: the window is this test's own; minimising it is a plain call.
    let _was_visible = unsafe { ShowWindow(window_of(fast.hwnd()), SW_MINIMIZE) };
    let (minimised, _heard) = counting(D3D_DRIVER_TYPE_WARP, fast.hwnd());
    let (other, heard) = counting(D3D_DRIVER_TYPE_WARP, slow.hwnd());
    assert_eq!(heard.iter().take(MEANWHILE).count(), MEANWHILE);
    drop(other);
    let buckets = end(minimised);
    println!("warp: minimised {buckets:?}");
    assert!(buckets.iter().all(|&n| n < MIN_ARRIVALS), "minimised: {buckets:?}");
    let hwnd = slow.hwnd();
    slow.close().unwrap();
    fast.close().unwrap();
    let mut gone = WgcProbe::default();
    assert!(gone.start(hwnd), "start spawns the thread whatever the window");
    assert_eq!(gone.wait(), Probed::Failed, "a gone window gives no count");
}
