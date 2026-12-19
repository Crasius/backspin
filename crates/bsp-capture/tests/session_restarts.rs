//! Capture sessions and the process's dedicated GPU memory (`bsp_capture::session`, Park).
//!
//! - **Restarts.** Every WGC session that starts and stops grows the process's dedicated GPU
//!   memory, about 29 MB per session on a monitor and 1 MB on a 640x360 window, and nothing the
//!   app can do gives it back: draining the pool, flushing the context, closing the device,
//!   `ClearState` and a flush after each stop, a kept or a new device (measured with this check
//!   on an RTX 5090; the same symptom upstream: robmikh/Win32CaptureSample issue 77). The cause
//!   lies in WGC or DWM. The app therefore never restarts a session to switch its capture off
//!   and on; it parks it (the next point), and starts a new one only for a new target, a new device
//!   or a run of its own. The restart checks stay as the record of that leak: each starts and stops
//!   [`SESSIONS`] sessions after [`WARM_UP`], asserts that each delivered [`FRAMES`] frames, and
//!   prints the growth per session; they assert no bound, since the app no longer depends on one. A
//!   run whose growth stays within [`BOUND`] means the leak is fixed upstream on that system.
//! - **Kept sessions.** The app's own path: one session, parked and resumed [`SESSIONS`] times
//!   after [`WARM_UP`], each resume until [`FRAMES`] frames. The growth between the two readings
//!   must stay within [`BOUND`], and no frame after a resume was composed before it.
//! - **A parked session's cost.** With no session, with a running one whose sink only counts,
//!   and with a parked one (whose callback hands each frame back unseen), each over five
//!   seconds: the compositor's and this process's 3D engine use, read at the same time, the
//!   session's callbacks per second and this process's CPU (`bsp_testkit::cpu`): printed, no
//!   bound.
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
use bsp_testkit::cpu;
use bsp_testkit::gpu::{DedicatedMemory, GpuProcess, utilization_3d};
use bsp_testkit::pattern::{PatternWindow, display_device, primary_monitor};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

/// Sessions or park and resume rounds before the first reading: what WGC sets up once per
/// process (the borderless access request, its own worker threads) is not a session's.
const WARM_UP: u32 = 2;
/// Sessions or rounds between the two readings.
const SESSIONS: u32 = 20;
/// Frames each session or round delivers before it stops or parks: about 400 ms at the window's
/// 60 fps, the session length that showed the leak.
const FRAMES: u32 = 24;
/// The growth over [`SESSIONS`] the kept-session checks allow: our own bound, below one 640x360
/// window session's leak times [`SESSIONS`] and below one monitor session's leak (module doc,
/// Restarts); the kept sessions grew it by 0.00 MB.
const BOUND: u64 = 8_000_000;
/// How long each park of the kept-session checks lasts.
const PARKED_FOR: Duration = Duration::from_millis(500);

#[test]
#[ignore = "gpu: opens a pattern window and starts and stops 22 WGC sessions on it"]
fn window_sessions_that_start_and_stop_grow_gpu_memory() {
    let _watchdog = Watchdog::new("window session restarts", Duration::from_secs(120));
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let readings = restarts(CaptureTarget::Window(window.hwnd()));
    window.close().unwrap();
    readings.print("window restarts");
}

#[test]
#[ignore = "gpu: opens a pattern window and starts and stops 22 WGC sessions on its monitor"]
fn monitor_sessions_that_start_and_stop_grow_gpu_memory() {
    let _watchdog = Watchdog::new("monitor session restarts", Duration::from_secs(120));
    // The window opens on the primary monitor and keeps its content changing, so every session
    // gets its frames.
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let readings = restarts(CaptureTarget::Monitor(primary_monitor()));
    window.close().unwrap();
    readings.print("monitor restarts");
}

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

#[test]
#[ignore = "gpu: opens a pattern window and reads the GPU and CPU use around its sessions"]
fn the_cost_of_a_parked_session_is_printed() {
    let _watchdog = Watchdog::new("parked session cost", Duration::from_secs(120));
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    let device = display_device().expect("the test device");
    for target in [CaptureTarget::Window(window.hwnd()), CaptureTarget::Monitor(primary_monitor())]
    {
        cost(&device, target);
    }
    window.close().unwrap();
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

/// [`WARM_UP`] sessions on `target`, a reading, [`SESSIONS`] sessions and a reading.
fn restarts(target: CaptureTarget) -> Readings {
    let device = display_device().expect("the test device");
    for _ in 0..WARM_UP {
        session(&device, target);
    }
    let before = DedicatedMemory::read(&device).expect("a reading before");
    for _ in 0..SESSIONS {
        session(&device, target);
    }
    let after = DedicatedMemory::read(&device).expect("a reading after");
    Readings { before, after }
}

/// One session on `target` that runs until it delivered [`FRAMES`] frames.
fn session(device: &ID3D11Device, target: CaptureTarget) {
    let (sink, frames) = counting_sink();
    let options = CaptureOptions::for_rate(FrameRate::fps(60));
    let capture = CaptureSession::start(device, target, &options, sink).expect("a started session");
    take_frames(&frames, None);
    capture.stop().expect("a stopped session");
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

/// How long each state of [`cost`] is measured.
const COST_SECONDS: u32 = 5;

/// The cost of `target`'s capture with no session, a running one whose sink only counts and a
/// parked one (module doc, A parked session's cost), each over [`COST_SECONDS`].
fn cost(device: &ID3D11Device, target: CaptureTarget) {
    let none = measure(None);
    let options = CaptureOptions::for_rate(FrameRate::fps(60));
    let (sink, frames) = counting_sink();
    let mut capture =
        CaptureSession::start(device, target, &options, sink).expect("a started session");
    take_frames(&frames, None);
    let running = measure(Some(&capture));
    capture.park();
    wait_parked();
    let parked = measure(Some(&capture));
    capture.stop().expect("a stopped session");
    for (state, used) in [("no session", none), ("running", running), ("parked", parked)] {
        used.print(&format!("{target:?} {state}"));
    }
}

/// What a state of [`cost`] used.
struct Use {
    compositor: f64,
    process: f64,
    /// The session's callbacks per second; 0 without a session.
    callbacks: f64,
    /// The process's CPU line of the meter (`bsp_testkit::cpu::report`).
    cpu: String,
}

impl Use {
    #[expect(clippy::print_stdout, reason = "the check's numbers")]
    fn print(&self, name: &str) {
        println!(
            "{name} over {COST_SECONDS} s: 3D use compositor {:.2} %, this process {:.2} %; \
             {:.1} callbacks/s; {}",
            self.compositor, self.process, self.callbacks, self.cpu
        );
    }
}

/// The compositor's and this process's 3D engine use, read at once, the callbacks of
/// `capture` and the process's CPU over [`COST_SECONDS`].
fn measure(capture: Option<&CaptureSession>) -> Use {
    let arrivals = || capture.map_or(0, |capture| capture.stats().arrivals);
    let pid = std::process::id();
    let from = (arrivals(), cpu::mark().expect("a CPU mark"));
    let own = std::thread::spawn(move || utilization_3d(GpuProcess::Pid(pid), COST_SECONDS));
    let compositor = utilization_3d(GpuProcess::Compositor, COST_SECONDS).expect("a reading");
    let process = own.join().expect("the reading thread").expect("a reading");
    let to = (arrivals(), cpu::mark().expect("a CPU mark"));
    let report = cpu::report(&from.1, &to.1).to_string();
    let cpu = report.lines().next().unwrap_or_default().to_owned();
    #[expect(clippy::cast_precision_loss, reason = "callback counts far below 2^52")]
    let callbacks = (to.0 - from.0) as f64 / f64::from(COST_SECONDS);
    Use { compositor, process, callbacks, cpu }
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
