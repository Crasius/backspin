//! The capture health check end to end (rule `pipeline`, PL-09; `crate::health`,
//! `crate::frame::content`): the pattern window of `crate::e2e_tests` in a child process on the
//! same seam as every engine e2e (rule `testing`, End to end): the engine starts scoped to the
//! child ([`own_scope`]), its game has an id of its own, the test waits for that game's buffer
//! ([`buffering_own_game`]) and its data folders are its own ([`RunRoot`]). The child switches
//! its window by the phase each line of its stdin names (`bsp_testkit::pattern::Phase`):
//!
//! 1. the counter for 3 s: no capture issue;
//! 2. black frames at the same rate until `BlackCapture` is raised (not before
//!    [`BLACK_AFTER`] less 1 s), then until two rebuilds of its budget ran (logged as "the
//!    capture was rebuilt");
//! 3. the counter until the issue clears;
//! 4. no presents until `StuckCapture` is raised, then until the budget's last rebuild ran; it
//!    prints the frames WGC delivered meanwhile, the evidence for the stuck rule's premise
//!    (`crate::health`, Stuck capture);
//! 5. the counter until the issue clears.
//!
//! With `BSP_E2E_TRACE=<folder>` (`crate::e2e_tests`, module doc) it writes the engine's trace
//! there, and `phases.csv`, the QPC time (100 ns) each phase started: phase 4 is a stall of many
//! seconds, so its pacer ticks show when the conversion thread woke to emit its duplicates.
//!
//! It needs a display, a GPU and NVENC, so the default test run skips it; run it when no game runs:
//! `cargo test -p bsp-engine --lib e2e_health -- --ignored --nocapture --test-threads=1`.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use bsp_model::control::Pipeline;
use bsp_model::stats::HealthIssue;
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::FrameRate;
use bsp_testkit::Watchdog;
use bsp_testkit::pattern::{PatternWindow, Phase};

use crate::Engine;
use crate::e2e_tests::{
    ChildProcess, FPS, RunRoot, buffering_own_game, own_scope, settings, start_trace,
    write_engine_trace,
};
use crate::frame::encode::seam;
use crate::frame::trace;
use crate::health::{BLACK_AFTER, MAX_RESTARTS, STUCK_AFTER};

/// Set for the child process that shows the phased pattern window.
const PHASED_CHILD: &str = "BSP_ENGINE_E2E_PHASED";

/// The child half of the check: the pattern window, switched to the phase each line of stdin
/// names (`black`, `frozen`, else the counter) until the parent closes stdin. It does nothing in
/// a plain `--ignored` run.
#[test]
#[ignore = "e2e: GPU, display (the phased pattern window process of the health e2e test)"]
fn e2e_phased_window_process() {
    if std::env::var_os(PHASED_CHILD).is_none() {
        return;
    }
    let _watchdog = Watchdog::new("phased pattern window process", Duration::from_secs(150));
    let window = PatternWindow::open((1280, 720), FrameRate::fps(FPS)).unwrap();
    // EOF is the parent's signal; a read error ends the window the same way.
    for line in std::io::stdin().lines().map_while(Result::ok) {
        window.show(match line.trim() {
            "black" => Phase::Black,
            "frozen" => Phase::Frozen,
            _ => Phase::Counter,
        });
    }
    window.close().unwrap();
}

/// How long until the published health `holds`, woken by each status the engine publishes;
/// `None` when it did not within `within` (the rule's own span plus slack, or the window of a
/// check that nothing comes).
fn wait_for(
    engine: &Engine,
    within: TimeSpan,
    holds: impl Fn(&[HealthIssue]) -> bool,
) -> Option<TimeSpan> {
    let start = QpcClock.now();
    let within = Duration::from_nanos(u64::try_from(within.as_hns()).unwrap_or(0) * 100);
    let status = engine.status_within(within, |status| holds(&status.health));
    status.map(|_| QpcClock.now().since(start))
}

/// Holds the phase until the control thread rebuilt the capture `count` times since `base`, the
/// process's count before (`crate::health`, Rebuild), woken by each rebuild; 20 s are only the
/// hang guard.
fn rebuilt(base: u32, count: u32) {
    let done = || seam::capture_rebuilds() >= base + count;
    seam::await_until(&format!("{count} capture rebuilds"), Duration::from_secs(20), done);
}

#[test]
#[ignore = "e2e: GPU, display"]
fn e2e_black_capture_is_raised_and_cleared_and_a_window_without_presents_is_stuck() {
    let black_on = |health: &[HealthIssue]| health.contains(&HealthIssue::BlackCapture);
    let stuck_on = |health: &[HealthIssue]| {
        health.iter().any(|i| matches!(i, HealthIssue::StuckCapture { .. }))
    };
    let none = |health: &[HealthIssue]| !black_on(health) && !stuck_on(health);
    let _watchdog = Watchdog::new("capture health e2e", Duration::from_secs(150));
    // A second subscriber in the same process is refused, which changes nothing here.
    let _log = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    // Declared first, so it drops last: after the engine has closed every file in it.
    let root = RunRoot::new("e2e-health");
    let trace_dir = start_trace();
    let mut phases = String::new();
    let mut phase = |window: &mut ChildProcess, name: &str| {
        writeln!(phases, "{name},{}", QpcClock.now().as_hns()).unwrap();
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
    let mut engine = Engine::start_scoped(root.paths(), Arc::new(QpcClock), sink, scope).unwrap();
    engine.apply_settings(&settings());
    buffering_own_game(&engine, &events, &mut Vec::new());
    // The one window in which nothing may come: 3 s of the counter raise no issue.
    let healthy = wait_for(&engine, TimeSpan::from_secs(3), |h| !none(h));
    let slack = TimeSpan::from_secs(3);

    // Each raised issue is held until its rebuilds ran: two for the black capture, the budget's
    // last for the stuck one (`crate::health`, Rebuild).
    let (budget, base) = (u32::try_from(MAX_RESTARTS).unwrap(), seam::capture_rebuilds());
    phase(&mut window, "black");
    let black = wait_for(&engine, BLACK_AFTER + slack, black_on);
    rebuilt(base, budget - 1);
    phase(&mut window, "counter");
    let content = wait_for(&engine, slack, none);

    let before = engine.status().stats.frames_captured;
    phase(&mut window, "frozen");
    let stuck = wait_for(&engine, STUCK_AFTER + slack, stuck_on);
    rebuilt(base, budget);
    let frozen_frames = engine.status().stats.frames_captured - before;
    phase(&mut window, "counter");
    let moving = wait_for(&engine, slack, none);
    let status = engine.status();
    Box::new(engine).shutdown();
    let exit = window.close();
    if let Some(dir) = trace_dir {
        write_engine_trace(&dir, &trace::take());
        std::fs::write(dir.join("phases.csv"), phases).unwrap();
    }
    println!(
        "healthy {healthy:?} (None: no issue in 3 s); black raised after {black:?}, cleared after \
         {content:?}; frozen: {frozen_frames} frames captured, stuck after {stuck:?}, cleared \
         after {moving:?}\nstatus {status:#?}"
    );
    assert!(exit.success(), "the pattern window process");
    assert_eq!(healthy, None, "the counter is content and moves");
    assert!(black.is_some_and(|t| t >= BLACK_AFTER - TimeSpan::from_secs(1)), "{black:?}");
    assert!(content.is_some(), "the first frame with content clears it");
    assert!(stuck.is_some(), "no presents, no frames: {frozen_frames} captured");
    assert!(moving.is_some(), "frames again clear it");
}
