//! The capture acceptance checks against the test's own pattern window (rule `testing`, End to
//! end). They need a display and a GPU, so they are ignored; run them when no game runs:
//! `cargo test -p bsp-capture --test pattern_capture -- --ignored --nocapture --test-threads 1`.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver};

use bsp_capture::{CaptureOptions, CaptureSession, CaptureTarget, CapturedFrame, TargetVisibility};
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};
use bsp_testkit::gpu::DedicatedMemory;
use bsp_testkit::pattern::{
    PatternWindow, Phase, Readback, decode_counter, display_device, texture_size,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

/// Frames the first check captures.
const CAPTURED: usize = 180;
/// The frames in a row a new size must hold before the pool follows it (`bsp_capture`'s `size`).
const HOLDS: usize = 15;
/// The same for a size that came with a jump, as [`PatternWindow::resize`] to another mode does.
const HOLDS_SET: usize = 4;

#[test]
#[ignore = "gpu: opens a pattern window and captures it through Windows.Graphics.Capture"]
fn a_pattern_window_captures_with_rising_stamps_and_readable_counters() {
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
        let counter =
            readback.read(frame.buffer.texture(), size.width, size.height, decode_counter);
        // The receiver outlives the session; a send after it is gone has nobody to tell.
        let _receiver_gone = frames_tx.send((frame.time, counter.ok().flatten()));
    })
    .unwrap();

    let frames: Vec<(Timestamp, Option<u32>)> = frames_rx.iter().take(CAPTURED).collect();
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

    assert_eq!(frames.len(), CAPTURED, "the session delivers until it is stopped");
    assert!(frames.windows(2).all(|pair| pair[0].0 < pair[1].0), "stamps must rise");
    assert!(decoded.len() * 100 >= frames.len() * 95, "counters unreadable in too many frames");
    assert!(decoded.windows(2).all(|pair| pair[0] < pair[1]), "each frame shows a newer counter");
    assert_eq!(stats.failures, 0);
    assert!(stats.frames >= u64::try_from(frames.len()).unwrap());
    assert!(rendered >= u64::try_from(frames.len()).unwrap());
}

/// The recorder reads a frame where WGC composed it, after the callback returned and while newer
/// frames come: a buffer that is held keeps its picture, and as long as one more than are held is
/// in the pool every composition still arrives.
#[test]
#[ignore = "gpu: opens a pattern window and captures it through Windows.Graphics.Capture"]
fn a_held_buffer_keeps_its_picture_while_the_frames_go_on() {
    const HELD: usize = 4;
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((640, 360), fps).unwrap();
    let device = display_device().unwrap();
    let mut readback = Readback::new(&device).unwrap();
    let mut read = move |frame: &CapturedFrame| {
        let size = frame.size;
        readback.read(frame.buffer.texture(), size.width, size.height, decode_counter).unwrap()
    };
    let (frames_tx, frames_rx) = mpsc::channel::<(Option<u32>, Option<u32>)>();
    let mut options = CaptureOptions::for_rate(fps);
    options.buffers = u32::try_from(HELD + 1).unwrap();
    let mut held = VecDeque::with_capacity(HELD);
    let target = CaptureTarget::Window(window.hwnd());
    let session = CaptureSession::start(&device, target, &options, move |frame| {
        if held.len() == HELD
            && let Some((oldest, first)) = held.pop_front()
        {
            // The receiver outlives the session; a send after it is gone has nobody to tell.
            let _receiver_gone = frames_tx.send((first, read(&oldest)));
        }
        let counter = read(&frame);
        held.push_back((frame, counter));
    })
    .unwrap();
    let frames: Vec<_> = frames_rx.iter().take(CAPTURED).collect();
    let stats = session.stop().unwrap();
    window.close().unwrap();

    let counters: Vec<u32> = frames.iter().filter_map(|(first, _)| *first).collect();
    println!("stats {stats:?}\ncounters {:?}..{:?}", counters.first(), counters.last());
    assert!(counters.len() * 100 >= frames.len() * 95, "counters unreadable in too many frames");
    assert!(frames.iter().all(|(first, later)| first == later), "the picture stays: {frames:?}");
    let odd: Vec<_> = counters.windows(2).filter(|pair| pair[0] >= pair[1]).collect();
    assert!(odd.is_empty(), "each frame shows a newer counter: {odd:?}");
    assert_eq!(stats.failures, 0);
}

/// Regression: the pool was made again for a new size while the consumer still read its surfaces.
/// It waits for the last of them, and the next picture lies on a surface of the new size.
#[test]
#[ignore = "gpu: opens a pattern window, resizes it and captures it through Windows.Graphics.Capture"]
fn a_new_size_waits_for_the_frames_on_their_way() {
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((960, 540), fps).unwrap();
    let device = display_device().unwrap();
    let mut readback = Readback::new(&device).unwrap();
    let mut read = move |frame: &CapturedFrame| {
        let size = frame.size;
        readback.read(frame.buffer.texture(), size.width, size.height, decode_counter).unwrap()
    };
    let mut options = CaptureOptions::for_rate(fps);
    options.buffers = 5;
    let (session, frames) = to_this_thread(&device, &window, options);
    let held: Vec<_> = frames.iter().take(3).map(|frame| (read(&frame), frame)).collect();
    window.resize((640, 360)).unwrap();
    // The new size holds, each picture of it gone back at once; the frames after them are withheld.
    let shown = frames.iter().filter(|frame| picture(frame) == (640, 360));
    assert_eq!(shown.take(HOLDS_SET).count(), HOLDS_SET);
    window.resize_for((640, 360), HOLDS as u64).unwrap();
    window.show(Phase::Frozen);
    let waiting = session.stats();
    assert!(held.iter().all(|(counter, frame)| *counter == read(frame)), "the pictures stay");
    drop(held);
    window.show(Phase::Counter);
    let resized = frames.recv().unwrap();
    let followed = session.stats();
    println!("waiting {waiting:?}\nfollowed {followed:?}");
    assert_eq!((waiting.recreations, followed.recreations), (0, 1), "once the last one was back");
    assert!(waiting.withheld > 0 && surface(&resized) == (640, 360));
    assert!(read(&resized).is_some());
    drop(resized);
    drop(frames);
    assert_eq!(session.stop().unwrap().pools, 0);
    window.close().unwrap();
}

/// Regression: a window that drew nothing after its new size never brought the frames that size must
/// hold for, so the recording kept a cut picture until the health check rebuilt the capture. To make
/// the pool again was not enough: Windows then brought no picture.
#[test]
#[ignore = "gpu: opens a pattern window, resizes it and captures it through Windows.Graphics.Capture"]
fn a_window_that_stands_still_at_a_new_size_is_shown_at_it() {
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((960, 540), fps).unwrap();
    let device = display_device().unwrap();
    let (mut session, frames) = to_this_thread(&device, &window, CaptureOptions::for_rate(fps));
    let (open, small) = ((960, 540), (640, 360));
    let next = |on: (u32, u32), of: (u32, u32)| {
        frames.iter().find(|frame| (surface(frame), picture(frame)) == (on, of)).unwrap()
    };
    // The second time it comes back to a size it stood still at before.
    for rebuilds in 1..=2 {
        window.show(Phase::Counter);
        window.resize(open).unwrap();
        next(open, open);
        window.show(Phase::Frozen);
        window.resize(small).unwrap();
        let cut = next(open, small).time;
        assert_eq!(session.settle(cut).unwrap(), None, "it may still draw");
        let later = cut + TimeSpan::from_secs(1);
        assert_eq!(session.settle(later).unwrap(), Some(FrameSize::new(small.0, small.1)));
        let later = next(small, small).time + TimeSpan::from_secs(1);
        assert_eq!(session.settle(later).unwrap(), None, "it has its size");
        assert_eq!(session.stats().rebuilds, rebuilds);
    }
    drop(frames);
    session.stop().unwrap();
    window.close().unwrap();
}

/// Regression: the pool was made again for nearly every size of a window dragged by its edge, and
/// each time left a buffer in GPU memory for good: 222 times and 1.26 GB in 2 s.
#[test]
#[ignore = "gpu: opens a pattern window, drags its edge and captures it through Windows.Graphics.Capture"]
fn a_dragged_window_costs_one_pool_and_its_picture_keeps_its_shape() {
    const NARROW: (u32, u32) = (960, 540);
    const WIDE: (u32, u32) = (1440, 540);
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open(NARROW, fps).unwrap();
    let device = display_device().unwrap();
    let (session, frames) = to_this_thread(&device, &window, CaptureOptions::for_rate(fps));
    let shapes = std::thread::spawn(move || {
        let mut shapes: Vec<_> = frames.iter().map(|frame| picture(&frame)).collect();
        shapes.dedup();
        shapes
    });
    window.resize_for(NARROW, 15).unwrap();
    let before = DedicatedMemory::read(&device).unwrap();
    for width in (NARROW.0..WIDE.0).step_by(8) {
        window.resize_for((width, 540), 2).unwrap();
    }
    window.resize_for(WIDE, 30).unwrap();
    let wide = session.stats();
    for width in (NARROW.0..WIDE.0).step_by(8).rev() {
        window.resize_for((width, 540), 2).unwrap();
    }
    window.resize_for(NARROW, 30).unwrap();
    let after = DedicatedMemory::read(&device).unwrap();
    let stats = session.stop().unwrap();
    window.close().unwrap();
    let shapes = shapes.join().unwrap();
    println!("wide {wide:?}\nstats {stats:?}\nshapes {shapes:?}\n{before:?}\n{after:?}");
    assert_eq!((wide.recreations, stats.recreations), (1, 2));
    assert_eq!(shapes, [NARROW, WIDE, NARROW], "cut to the pool's, then the last one stands");
    assert!(wide.last_unshown.is_none() && stats.last_unshown.is_some());
    // Two buffers of the wide size are 6.2 MB.
    assert!(after.counter.saturating_sub(before.counter) < 10_000_000);
}

/// A change of the display mode and full screen on and off are followed within the frames a size
/// must hold: a few for one the window was set to, and those of a drag for a title bar's height.
#[test]
#[ignore = "gpu: opens a pattern window, resizes it and captures it through Windows.Graphics.Capture"]
fn a_new_mode_is_followed_within_the_frames_it_must_hold() {
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((1920, 1080), fps).unwrap();
    let device = display_device().unwrap();
    let (session, frames) = to_this_thread(&device, &window, CaptureOptions::for_rate(fps));
    let mut newest = frames.recv().unwrap().time;
    let modes = [
        ((2560, 1440), HOLDS_SET),
        ((1920, 1080), HOLDS_SET),
        ((1920, 1017), HOLDS),
        ((2560, 1440), HOLDS_SET),
        ((1280, 747), HOLDS_SET),
    ];
    for (n, (mode, holds)) in modes.into_iter().enumerate() {
        let before = session.stats();
        window.resize(mode).unwrap();
        // The last picture of the size before; on a busy machine several are still on their way.
        let former = window.presents().last().unwrap().presented;
        let mut cut = 0;
        let first = loop {
            let frame = frames.recv().unwrap();
            if surface(&frame) == mode {
                break frame;
            }
            (cut, newest) = (cut + u64::from(frame.time > former), frame.time);
        };
        let after = session.stats();
        let (took, unseen) =
            (first.time.since(newest).as_secs_f64() * 1e3, after.withheld - before.withheld);
        println!(
            "{mode:?}: {cut} pictures on the old surfaces, {unseen} unseen, {took:.0} ms without one"
        );
        assert_eq!((picture(&first), after.recreations), (mode, n as u64 + 1));
        // One was composed before the window had the size, or waited for one that was out.
        assert!(cut + unseen <= holds as u64 + 3, "{cut} and {unseen}");
    }
    drop(frames);
    session.stop().unwrap();
    window.close().unwrap();
}

fn picture(frame: &CapturedFrame) -> (u32, u32) {
    (frame.size.width, frame.size.height)
}

/// The size of the frame's texture.
fn surface(frame: &CapturedFrame) -> (u32, u32) {
    texture_size(frame.buffer.texture())
}

/// Regression: a stop or a rebuild closed the pool under the frames the video thread still read, at
/// first at once, then after it had held up whoever stopped it for a second. A frame that is out keeps
/// its pool, and the last one that comes back closes it.
#[test]
#[ignore = "gpu: opens a pattern window and captures it through Windows.Graphics.Capture"]
fn a_pool_that_has_to_go_goes_with_its_last_frame_and_nobody_waits_for_it() {
    let fps = FrameRate::fps(60);
    let window = PatternWindow::open((640, 360), fps).unwrap();
    let device = display_device().unwrap();
    let mut readback = Readback::new(&device).unwrap();
    let mut read = move |frame: &CapturedFrame| {
        let size = frame.size;
        readback.read(frame.buffer.texture(), size.width, size.height, decode_counter).unwrap()
    };
    let mut options = CaptureOptions::for_rate(fps);
    options.buffers = 4;
    let (mut session, frames) = to_this_thread(&device, &window, options);
    let three = |read: &mut dyn FnMut(&CapturedFrame) -> Option<u32>| {
        let held: Vec<_> = frames.iter().take(3).map(|frame| (read(&frame), frame)).collect();
        assert!(held.iter().all(|(counter, _)| counter.is_some()));
        held
    };
    let mut former = three(&mut read);
    // This thread holds the frames: a rebuild that waited for them would not come back.
    session.rebuild().unwrap();
    assert_eq!(session.stats().pools, 2);
    // The new session brings pictures while the old one's stay.
    let later = frames.iter().skip(4).take(30).filter_map(|frame| read(&frame)).last();
    assert!(former.iter().all(|(counter, frame)| *counter == read(frame) && later > *counter));
    let last = former.pop();
    drop(former);
    assert_eq!(session.stats().pools, 2, "one is still out");
    drop(last);
    assert_eq!(session.stats().pools, 1);

    let held = three(&mut read);
    assert_eq!(session.stop().unwrap().pools, 1);
    assert!(held.iter().all(|(counter, frame)| *counter == read(frame)), "the pictures stay");
    window.close().unwrap();
}

/// A session on `window` that hands its frames to the test's thread.
fn to_this_thread(
    device: &ID3D11Device,
    window: &PatternWindow,
    options: CaptureOptions,
) -> (CaptureSession, Receiver<CapturedFrame>) {
    let (tx, rx) = mpsc::channel();
    let target = CaptureTarget::Window(window.hwnd());
    let session = CaptureSession::start(device, target, &options, move |frame| {
        // The receiver outlives the session's frames of interest; one after it goes back at once.
        let _receiver_gone = tx.send(frame);
    });
    (session.expect("a started session"), rx)
}

/// The cursor option changes in the running session: the frames go on with rising stamps, on the
/// same session (no rebuild), whichever way it is switched.
#[test]
#[ignore = "gpu: opens a pattern window and captures it through Windows.Graphics.Capture"]
fn the_cursor_switches_in_the_running_session_and_its_frames_go_on() {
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
        // Sixty frames, then the switch while they arrive.
        let from = stamps.len();
        while stamps.len() < from + 60 {
            stamps.push(frames_rx.recv().unwrap());
        }
        session.set_cursor(cursor).unwrap();
        assert!(session.setup().cursor_applied, "cursor {cursor}");
    }
    while stamps.len() < 240 {
        stamps.push(frames_rx.recv().unwrap());
    }
    let stats = session.stop().unwrap();
    window.close().unwrap();

    println!("stats {stats:?}\n{} frames", stamps.len());
    assert!(stamps.windows(2).all(|pair| pair[0] < pair[1]), "stamps must rise");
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

/// Frames in a row at the new size with a readable counter that end the wait after a resize: more
/// than [`HOLDS`], so the pool followed.
const SETTLED: usize = 20;

/// Regression: frames in flight while a growing game window recreated the frame pool failed the
/// engine's copy (`texture is 3826x2153, expected 3842x2192`).
#[test]
#[ignore = "gpu: opens a pattern window, resizes it and captures it through Windows.Graphics.Capture"]
fn a_window_that_changes_its_size_keeps_delivering_frames_that_fit_their_textures() {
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
        let read = readback.read(frame.buffer.texture(), size.0, size.1, decode_counter);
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
    // A burst of one resize per frame that ends at the size it began with.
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
    assert_eq!(stats.recreations, steps.len() as u64, "one a size that held, none in the burst");
    assert!(stats.frames >= u64::try_from(seen.len()).unwrap());
}

/// Receives frames into `seen` until [`SETTLED`] in a row show `size` with a readable counter.
fn settle(frames: &Receiver<Seen>, size: (u32, u32), seen: &mut Vec<Seen>) {
    let mut in_a_row = 0;
    while in_a_row < SETTLED {
        let frame = frames.recv().expect("the session delivers while the window settles");
        let settled = frame.size == size && frame.counter.is_some();
        in_a_row = if settled { in_a_row + 1 } else { 0 };
        seen.push(frame);
    }
}
