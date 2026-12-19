//! The capture acceptance checks against the test's own pattern window (rule `testing`, End to
//! end). They need a display and a GPU, so they are ignored; run them when no game runs:
//! `cargo test -p bsp-capture --test pattern_capture -- --ignored --nocapture --test-threads 1`.

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use bsp_capture::{CaptureOptions, CaptureSession, CaptureTarget, TargetVisibility};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::FrameRate;
use bsp_testkit::Watchdog;
use bsp_testkit::pattern::{PatternWindow, Readback, decode_counter, display_device};

#[test]
#[ignore = "gpu: opens a pattern window and captures it through Windows.Graphics.Capture"]
fn a_pattern_window_captures_at_60_fps_with_rising_stamps_and_readable_counters() {
    let _watchdog = Watchdog::new("pattern capture", Duration::from_secs(30));
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((640, 360), fps).unwrap();
    let target = CaptureTarget::Window(window.hwnd());
    assert_eq!(target.visibility(), TargetVisibility::Visible);

    let device = display_device().unwrap();
    let mut readback = Readback::new(&device).unwrap();
    let (frames_tx, frames_rx) = mpsc::channel::<(Timestamp, Option<u32>)>();
    let options = CaptureOptions::for_rate(fps);
    let session = CaptureSession::start(&device, target, &options, move |frame| {
        // The staging copy is the test's own check; the pipeline never reads frames back (PL-06).
        let size = frame.size;
        let counter = readback.read(frame.texture, size.width, size.height, decode_counter);
        // The receiver outlives the session; a send after it is gone has nobody to tell.
        let _receiver_gone = frames_tx.send((frame.time, counter.ok().flatten()));
    })
    .unwrap();

    // Three seconds of capture, measured by the frames' own stamps.
    let mut frames: Vec<(Timestamp, Option<u32>)> = Vec::new();
    while let Ok(frame) = frames_rx.recv_timeout(Duration::from_secs(5)) {
        frames.push(frame);
        if frame.0.since(frames[0].0) >= TimeSpan::from_secs(3) {
            break;
        }
    }
    let setup = session.setup();
    let stats = session.stop().unwrap();
    let rendered = window.close().unwrap();
    assert_eq!(target.visibility(), TargetVisibility::Gone);

    let decoded: Vec<u32> = frames.iter().filter_map(|f| f.1).collect();
    let span = frames.last().unwrap().0.since(frames[0].0);
    println!(
        "setup {setup:?}\nstats {stats:?}\nrendered {rendered}, captured {} in {span}, decoded {}, \
         counters {:?}..{:?}",
        frames.len(),
        decoded.len(),
        decoded.first(),
        decoded.last(),
    );

    // 60 fps for 3 s is 180 frames; WGC may skip a composition now and then.
    assert!(frames.len() >= 162, "only {} frames in 3 s", frames.len());
    assert!(frames.windows(2).all(|pair| pair[0].0 < pair[1].0), "stamps must rise");
    assert!(decoded.len() * 100 >= frames.len() * 95, "counters unreadable in too many frames");
    assert!(decoded.windows(2).all(|pair| pair[0] < pair[1]), "each frame shows a newer counter");
    assert_eq!(stats.failures, 0);
    assert!(stats.frames >= u64::try_from(frames.len()).unwrap());
    assert!(rendered >= u64::try_from(frames.len()).unwrap());
}

/// The cursor option changes in the running session: the frames go on with rising stamps, on the
/// same session (no rebuild), whichever way it is switched.
#[test]
#[ignore = "gpu: opens a pattern window and captures it through Windows.Graphics.Capture"]
fn the_cursor_switches_in_the_running_session_without_a_gap_in_the_frames() {
    let _watchdog = Watchdog::new("pattern cursor capture", Duration::from_secs(30));
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((640, 360), fps).unwrap();
    let device = display_device().unwrap();
    let (frames_tx, frames_rx) = mpsc::channel::<Timestamp>();
    let target = CaptureTarget::Window(window.hwnd());
    let options = CaptureOptions::for_rate(fps);
    let mut session = CaptureSession::start(&device, target, &options, move |frame| {
        // The receiver outlives the session; a send after it is gone has nobody to tell.
        let _receiver_gone = frames_tx.send(frame.time);
    })
    .unwrap();
    assert!(session.setup().cursor_applied);

    let mut stamps: Vec<Timestamp> = Vec::new();
    for cursor in [true, false, true] {
        // A second of frames, then the switch while they arrive.
        let from = stamps.len();
        while stamps.len() < from + 60 {
            stamps.push(frames_rx.recv_timeout(Duration::from_secs(5)).unwrap());
        }
        session.set_cursor(cursor).unwrap();
        assert!(session.setup().cursor_applied, "cursor {cursor}");
    }
    while stamps.len() < 240 {
        stamps.push(frames_rx.recv_timeout(Duration::from_secs(5)).unwrap());
    }
    let stats = session.stop().unwrap();
    window.close().unwrap();

    let gaps = stamps.windows(2).map(|pair| pair[1].since(pair[0]));
    let longest = gaps.clone().max().unwrap();
    println!("stats {stats:?}\n{} frames, longest gap {longest}", stamps.len());
    assert!(gaps.clone().all(|gap| gap > TimeSpan::from_hns(0)), "stamps must rise");
    // A new session would cost its setup; a switch costs no more than a skipped composition.
    assert!(longest < TimeSpan::from_millis(100), "a {longest} gap");
    assert_eq!((stats.rebuilds, stats.failures, stats.recreations), (0, 0, 0), "{stats:?}");
}

/// What the resize check's sink saw of one frame.
#[derive(Clone, Copy, Debug)]
struct Seen {
    size: (u32, u32),
    /// The read-back copied the picture: it lay within the frame's texture, as the engine's
    /// capture copy needs.
    copied: bool,
    counter: Option<u32>,
}

/// Frames in a row at the new size with a readable counter that end the wait after a resize.
const SETTLED: usize = 10;

/// Regression: frames in flight while a growing game window recreated the frame pool failed the
/// engine's copy (`texture is 3826x2153, expected 3842x2192`).
#[test]
#[ignore = "gpu: opens a pattern window, resizes it and captures it through Windows.Graphics.Capture"]
fn a_window_that_changes_its_size_keeps_delivering_frames_that_fit_their_textures() {
    let _watchdog = Watchdog::new("pattern resize capture", Duration::from_secs(90));
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((640, 360), fps).unwrap();
    let device = display_device().unwrap();
    let mut readback = Readback::new(&device).unwrap();
    let (frames_tx, frames_rx) = mpsc::channel::<Seen>();
    let target = CaptureTarget::Window(window.hwnd());
    let options = CaptureOptions::for_rate(fps);
    let session = CaptureSession::start(&device, target, &options, move |frame| {
        let size = (frame.size.width, frame.size.height);
        // The read-back copies the picture as the engine does and refuses one that exceeds the
        // texture as the engine's copy does.
        let read = readback.read(frame.texture, size.0, size.1, decode_counter);
        let seen = Seen { size, copied: read.is_ok(), counter: read.ok().flatten() };
        // The receiver outlives the session; a send after it is gone has nobody to tell.
        let _receiver_gone = frames_tx.send(seen);
    })
    .unwrap();

    let mut seen = Vec::new();
    settle(&frames_rx, (640, 360), &mut seen);
    // Growing, shrinking, wider but lower and both larger, each waited out.
    let steps = [(960, 540), (640, 360), (1024, 300), (800, 600), (1280, 720)];
    for size in steps {
        window.resize(size).unwrap();
        settle(&frames_rx, size, &mut seen);
    }
    // A burst of one resize per frame, so compositions are in flight at the recreations.
    let burst = [(1344, 756), (1280, 720)];
    for size in burst.into_iter().cycle().take(20) {
        window.resize(size).unwrap();
    }
    settle(&frames_rx, burst[1], &mut seen);
    let stats = session.stop().unwrap();
    window.close().unwrap();

    let failed = seen.iter().filter(|f| !f.copied).count();
    let resizes = steps.len() + 20;
    println!(
        "stats {stats:?}\n{resizes} resizes, {} frames, {failed} failed copies, {} stale \
         surfaces, {} failures",
        seen.len(),
        stats.stale,
        stats.failures,
    );
    assert_eq!(failed, 0, "frames whose picture exceeded their texture");
    // Each waited-out step changes the content size, and the burst does at least once.
    assert!(stats.recreations > u64::try_from(steps.len()).unwrap());
    assert!(stats.frames >= u64::try_from(seen.len()).unwrap());
}

/// Receives frames into `seen` until [`SETTLED`] in a row show `size` with a readable counter.
fn settle(frames: &Receiver<Seen>, size: (u32, u32), seen: &mut Vec<Seen>) {
    let mut in_a_row = 0;
    while in_a_row < SETTLED {
        let frame = frames
            .recv_timeout(Duration::from_secs(5))
            .expect("a frame within 5 s of the last while the window settles at its size");
        let settled = frame.size == size && frame.counter.is_some();
        in_a_row = if settled { in_a_row + 1 } else { 0 };
        seen.push(frame);
    }
}
