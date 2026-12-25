//! Capture sessions and the process's dedicated GPU memory (`bsp_capture::session`, Park).
//!
//! - **Why the app parks.** Every WGC session that starts and stops grows the process's dedicated
//!   GPU memory, about 29 MB per session on a monitor and 1 MB on a 640x360 window, and nothing
//!   the app can do gives it back: draining the pool, flushing the context, closing the device,
//!   `ClearState` and a flush after each stop, a kept or a new device (measured on an RTX 5090;
//!   the same symptom upstream: robmikh/Win32CaptureSample issue 77). The cause lies in WGC or
//!   DWM. The app therefore never restarts a session to switch its capture off and on; it parks
//!   it, and starts a new one only for a new target, a new device or a run of its own.
//! - **Kept sessions.** The app's own path: one session, parked and resumed [`SESSIONS`] times
//!   after [`WARM_UP`], each resume until [`FRAMES`] frames. The growth between the two readings
//!   must stay within [`BOUND`], and no frame after a resume was composed before it.
//!
//! Both readers of [`DedicatedMemory`] are printed; a bound applies to the performance counter,
//! the reading that showed the growth. They need a display and a GPU, so they are ignored.
//! The monitor checks capture the whole primary monitor, not only the test's window, so they run
//! only while nothing but the test's own window is on screen; never while a game runs (rule
//! `testing`, End to end):
//! `cargo test -p bsp-capture --test session_restarts -- --ignored --nocapture --test-threads 1`.

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use bsp_capture::{CaptureOptions, CaptureSession, CaptureTarget, CapturedFrame};
use bsp_model::time::{Clock, QpcClock, Timestamp};
use bsp_model::units::FrameRate;
use bsp_testkit::Watchdog;
use bsp_testkit::gpu::DedicatedMemory;
use bsp_testkit::pattern::{PatternWindow, display_device, primary_monitor};

/// Park and resume rounds before the first reading: what WGC sets up once per process (the
/// borderless access request, its own worker threads) is not a session's.
const WARM_UP: u32 = 2;
/// Rounds between the two readings.
const SESSIONS: u32 = 20;
/// Frames each round delivers before it parks: about 400 ms at the window's 60 fps, the session
/// length that showed the leak.
const FRAMES: u32 = 24;
/// The growth over [`SESSIONS`] the kept-session checks allow: our own bound, below one 640x360
/// window session's leak times [`SESSIONS`] and below one monitor session's leak (module doc,
/// Why the app parks); the kept sessions grew it by 0.00 MB.
const BOUND: u64 = 8_000_000;
/// How long each park of the kept-session checks lasts.
const PARKED_FOR: Duration = Duration::from_millis(500);

#[test]
#[ignore = "gpu: opens a pattern window and parks and resumes one WGC session on it 22 times"]
fn a_window_session_kept_across_parks_leaves_no_gpu_memory_behind() {
    let _watchdog = Watchdog::new("window session parks", Duration::from_secs(120));
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let readings = parks(CaptureTarget::Window(window.hwnd()));
    window.close().unwrap();
    readings.check("window parks");
}

#[test]
#[ignore = "gpu: opens a pattern window and parks and resumes one WGC session on its monitor"]
fn a_monitor_session_kept_across_parks_leaves_no_gpu_memory_behind() {
    let _watchdog = Watchdog::new("monitor session parks", Duration::from_secs(120));
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let readings = parks(CaptureTarget::Monitor(primary_monitor()));
    window.close().unwrap();
    readings.check("monitor parks");
}

/// The two readings of a run (module doc).
struct Readings {
    before: DedicatedMemory,
    after: DedicatedMemory,
}

impl Readings {
    /// Prints both readers' growth per session or round.
    #[expect(clippy::print_stdout, reason = "the check's numbers")]
    fn print(&self, name: &str) {
        let Self { before, after } = self;
        let per_session = |a: u64, b: u64| (mb(b) - mb(a)) / f64::from(SESSIONS);
        println!(
            "{name}: {SESSIONS} after {WARM_UP}; counter {:.1} -> {:.1} MB ({:.2} MB each); DXGI \
             {:.1} -> {:.1} MB ({:.2} MB each)",
            mb(before.counter),
            mb(after.counter),
            per_session(before.counter, after.counter),
            mb(before.dxgi),
            mb(after.dxgi),
            per_session(before.dxgi, after.dxgi),
        );
    }

    /// [`Readings::print`], then the counter's growth against [`BOUND`].
    fn check(&self, name: &str) {
        self.print(name);
        let grew = self.after.counter.saturating_sub(self.before.counter);
        assert!(grew <= BOUND, "{name}: dedicated GPU memory grew {:.1} MB", mb(grew));
    }
}

/// One session on `target`: [`WARM_UP`] rounds of resume, [`FRAMES`] frames and park, a
/// reading, [`SESSIONS`] rounds and a reading; each park checked as the module doc says.
fn parks(target: CaptureTarget) -> Readings {
    let device = display_device().expect("the test device");
    let options = CaptureOptions::for_rate(FrameRate::fps(60));
    let (sink, frames) = counting_sink();
    let mut capture =
        CaptureSession::start(&device, target, &options, sink).expect("a started session");
    take_frames(&frames, None);
    let round = |capture: &mut CaptureSession| {
        capture.park();
        wait_parked();
        let (sink, frames) = counting_sink();
        let resumed = QpcClock.now();
        capture.resume(sink).expect("a resumed session");
        take_frames(&frames, Some(resumed));
    };
    for _ in 0..WARM_UP {
        round(&mut capture);
    }
    let before = DedicatedMemory::read(&device).expect("a reading before");
    for _ in 0..SESSIONS {
        round(&mut capture);
    }
    let after = DedicatedMemory::read(&device).expect("a reading after");
    let stats = capture.stop().expect("a stopped session");
    assert_eq!(stats.rebuilds, 0, "one session throughout");
    Readings { before, after }
}

/// Stays parked for [`PARKED_FOR`], as a game stays behind another one.
#[expect(clippy::disallowed_methods, reason = "the check holds the park for a span")]
fn wait_parked() {
    std::thread::sleep(PARKED_FOR);
}

/// A sink that sends each frame's stamp, and its receiver.
fn counting_sink() -> (impl FnMut(&CapturedFrame<'_>) + Send + 'static, Receiver<Timestamp>) {
    let (tx, rx) = mpsc::channel();
    let sink = move |frame: &CapturedFrame<'_>| {
        // The receiver outlives the sink while frames are wanted; a send after it is gone has
        // nobody to tell.
        let _receiver_gone = tx.send(frame.time);
    };
    (sink, rx)
}

/// Waits for [`FRAMES`] frames, each within 5 s; with `resumed`, none composed before it.
fn take_frames(frames: &Receiver<Timestamp>, resumed: Option<Timestamp>) {
    for _ in 0..FRAMES {
        let after = if resumed.is_some() { "a resume" } else { "the start" };
        let received = frames.recv_timeout(Duration::from_secs(5));
        assert!(received.is_ok(), "a frame within 5 s of {after}");
        let Ok(time) = received else { return };
        if let Some(resumed) = resumed {
            assert!(time >= resumed, "a frame composed before the resume: {time:?} < {resumed:?}");
        }
    }
}

#[expect(clippy::cast_precision_loss, reason = "memory sizes far below 2^52, printed in MB")]
fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}
