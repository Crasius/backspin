//! The capture health check end to end (rule `pipeline`, PL-09; `crate::health`,
//! `crate::frame::content`): the pattern window of `crate::e2e_tests` in a child process on the
//! same seam as every engine e2e (rule `testing`, End to end): the engine starts scoped to the
//! child ([`own_scope`]), its game has an id of its own, the test waits for that game's buffer
//! ([`buffering_own_game`]) and its data folders are its own ([`RunRoot`]). The child switches
//! its window by the phase each line of its stdin names (`bsp_testkit::pattern::Phase`):
//!
//! 1. the counter for [`HEALTHY`] encoded frames: no status names a capture issue;
//! 2. the counter in a window dragged narrower and back for longer than the stuck rule's span
//!    ([`drag`]): no picture of it may be shown (`bsp_capture`'s `size`), and no status calls the
//!    capture stuck;
//! 3. black frames at the same rate until `BlackCapture` is raised, then until two rebuilds of
//!    its budget ran (logged as "the capture was rebuilt");
//! 4. the counter until the issue clears;
//! 5. no presents until `StuckCapture` is raised, then until the budget's last rebuild ran; it
//!    prints the frames WGC delivered meanwhile, the evidence for the stuck rule's premise
//!    (`crate::health`, Stuck capture);
//! 6. the counter until the issue clears;
//! 7. a new size and no presents after it ([`shrink`]), until the capture is rebuilt for it
//!    (`bsp_capture`'s `size`): the health check has no try left by then.
//!
//! Each wait blocks on the status that shows the change or on the rebuild itself. How long an
//! issue takes to rise is `crate::health`'s own rule, tested on its stamps.
//!
//! With `BSP_E2E_TRACE=<folder>` (`crate::e2e_tests`, module doc) it writes the engine's trace
//! there, and `phases.csv`, the time (100 ns) of the last packet before each phase: phase 5 is a
//! stall of many seconds, so its pacer ticks show when the video thread woke to emit its
//! duplicates.
//!
//! It needs a display, a GPU and NVENC, so the default test run skips it; run it when no game runs:
//! `cargo test -p bsp-engine --lib e2e_health -- --ignored --nocapture --test-threads=1`.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::mpsc;

use bsp_model::control::Pipeline;
use bsp_model::stats::HealthIssue;
use bsp_model::units::FrameRate;
use bsp_testkit::pattern::{PatternWindow, Phase};

use crate::Engine;
use crate::clock::SharedClock;
use crate::e2e_tests::{
    ChildProcess, FPS, RunRoot, buffering_own_game, frames, own_scope, settings, start_trace,
    write_engine_trace,
};
use crate::frame::encode::seam;
use crate::frame::trace;
use crate::health::MAX_RESTARTS;

/// Set for the child process that shows the phased pattern window.
const PHASED_CHILD: &str = "BSP_ENGINE_E2E_PHASED";
/// The seconds of frames the healthy phase encodes, above the stuck rule's span.
const HEALTHY: u32 = 4;
/// The window's size.
const OPEN: (u32, u32) = (1280, 720);

/// Drags the window's right edge to 1000 pixels and back twice, a new width every second frame:
/// 280 frames, 4.7 s, against the stuck rule's 3.
fn drag(window: &PatternWindow) {
    let widths = || (1000..OPEN.0).step_by(8);
    for width in widths().rev().chain(widths()).chain(widths().rev()).chain(widths()) {
        window.resize_for((width, OPEN.1), 2).unwrap();
    }
    window.resize(OPEN).unwrap();
}

/// Makes the window smaller and draws nothing in it any more.
fn shrink(window: &PatternWindow) {
    window.show(Phase::Frozen);
    window.resize((960, 540)).unwrap();
}

/// The child half of the check: the pattern window, switched to the phase each line of stdin
/// names (`drag`, `shrink`, `black`, `frozen`, else the counter) until the parent closes stdin. It does
/// nothing in a plain `--ignored` run.
#[test]
#[ignore = "e2e: GPU, display (the phased pattern window process of the health e2e test)"]
fn e2e_phased_window_process() {
    if std::env::var_os(PHASED_CHILD).is_none() {
        return;
    }
    let window = PatternWindow::open(OPEN, FrameRate::fps(FPS)).unwrap();
    // EOF is the parent's signal; a read error ends the window the same way.
    for line in std::io::stdin().lines().map_while(Result::ok) {
        match line.trim() {
            "drag" => drag(&window),
            "shrink" => shrink(&window),
            "black" => window.show(Phase::Black),
            "frozen" => window.show(Phase::Frozen),
            _ => window.show(Phase::Counter),
        }
    }
    window.close().unwrap();
}

/// Holds the phase until the control thread rebuilt the capture `count` times since `base`, the
/// process's count before (`crate::health`, Rebuild), woken by each rebuild.
fn rebuilt(base: u32, count: u32) {
    seam::await_until(|| seam::capture_rebuilds() >= base + count);
}

#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_black_capture_is_raised_and_cleared_and_a_window_without_presents_is_stuck() {
    let black_on = |health: &[HealthIssue]| health.contains(&HealthIssue::BlackCapture);
    let stuck_on = |health: &[HealthIssue]| {
        health.iter().any(|i| matches!(i, HealthIssue::StuckCapture { .. }))
    };
    let none = |health: &[HealthIssue]| !black_on(health) && !stuck_on(health);
    // A second subscriber in the same process is refused, which changes nothing here.
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-health");
    let trace_dir = start_trace();
    let mut phases = String::new();
    let mut phase = |window: &mut ChildProcess, name: &str| {
        writeln!(phases, "{name},{}", seam::last_pts().as_hns()).unwrap();
        window.send_line(name);
    };
    let mut window =
        ChildProcess::start("e2e_health_tests::e2e_phased_window_process", PHASED_CHILD, "1");
    let (sender, events) = mpsc::channel();
    let sink = Box::new(move |event| {
        // The receiver outlives the engine; a send after it is gone has nobody to tell.
        let _gone = sender.send(event);
    });
    let scope = own_scope(&window);
    let clock = Arc::new(SharedClock::default());
    let mut engine = Engine::start_scoped(root.paths(), clock, sink, scope).unwrap();
    engine.apply_settings(&settings());
    buffering_own_game(&engine, &events, &mut Vec::new());
    let encoded = engine.status().stats.frames_encoded;
    engine.await_status(|status| {
        assert!(none(&status.health), "the counter is content and moves: {status:?}");
        status.stats.frames_encoded >= encoded + frames(HEALTHY)
    });

    let before = engine.status().stats.frames_captured;
    phase(&mut window, "drag");
    engine.await_status(|status| {
        assert!(none(&status.health), "a dragged window is composed: {status:?}");
        status.stats.frames_captured >= before + frames(2)
    });

    // Each raised issue is held until its rebuilds ran: two for the black capture, the budget's
    // last for the stuck one (`crate::health`, Rebuild).
    let (budget, base) = (u32::try_from(MAX_RESTARTS).unwrap(), seam::capture_rebuilds());
    phase(&mut window, "black");
    engine.await_status(|status| black_on(&status.health));
    rebuilt(base, budget - 1);
    phase(&mut window, "counter");
    engine.await_status(|status| none(&status.health));

    let before = engine.status().stats.frames_captured;
    phase(&mut window, "frozen");
    engine.await_status(|status| stuck_on(&status.health));
    rebuilt(base, budget);
    let frozen_frames = engine.status().stats.frames_captured - before;
    phase(&mut window, "counter");
    let status = engine.await_status(|status| none(&status.health));
    phase(&mut window, "shrink");
    rebuilt(base, budget + 1);
    Box::new(engine).shutdown();
    let exit = window.close();
    if let Some(dir) = trace_dir {
        write_engine_trace(&dir, &trace::take());
        std::fs::write(dir.join("phases.csv"), phases).unwrap();
    }
    println!("frozen: {frozen_frames} frames captured\nstatus {status:#?}");
    assert!(exit.success(), "the pattern window process");
}
