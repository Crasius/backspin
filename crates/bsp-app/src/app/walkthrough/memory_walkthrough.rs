//! Memory (UM-02): the app over a library of real clips, driven as the user drives it (the window
//! coming to lie under a pointer nobody moved, which loads nothing; a rest on a card that loads its
//! clip ahead and plays the hover preview, the Viewer playing, Trim, the full-screen player, the
//! settings, ten rounds of the Viewer), with the heap's live bytes ([`ui_base::platform::heap`])
//! read after each step. Leaving a view gives its memory back: the heap returns to within
//! [`LEFT_ALLOWANCE`] of the library's.
//!
//! A left view's decode threads and workers end on their own, so its measurement waits for their
//! ends: the app settled (its workers done) and every player decode thread ended and dropped
//! what it held (`ui_player::test_support::decoders_ended`), then one read of the heap
//! ([`left_bytes`]). No step waits a fixed time or samples the heap until it looks right; the
//! first version sampled every step for half a second, five seconds in all (RS-TEST-06).
//!
//! The heap is process-wide. Nextest already starts a process per test. Under libtest this
//! walkthrough starts a child where it is the only test. `cargo test -p bsp-app memory_ --
//! --nocapture` prints the curve. The players run on bsp-decode's pattern backend here (a test
//! build decodes nothing), whose frames are on the counted heap; the video memory a GPU decoder
//! takes is the memory tour's.

use std::fmt::Write as _;
use std::process::Command;
use std::time::Duration;

use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui::{Event, Key};
use egui_kittest::kittest::Queryable;
use ui_base::platform::heap::live_bytes;
use ui_editor::Mode;

use super::viewer_walkthrough::open_viewer;
use super::{Clip, Stage, World};
use crate::app::nav::{Page, Section};

const MB: usize = 1024 * 1024;
/// What a view may leave on the heap once left, over the library's: our own bound, room for what
/// the font atlas and egui's text caches keep of a view seen once.
const LEFT_ALLOWANCE: usize = 2 * MB;
/// Viewer rounds of the last step, each on another clip.
const ROUNDS: u128 = 10;
const CLIPS: u128 = 12;
/// Frames a pointer nobody moved stays on a card: a quarter second of the harness's time each.
const STILL_FRAMES: usize = 8;
/// The hang guard of one measurement: far above what closing a clip's decoder takes.
const LEFT_GUARD: Duration = Duration::from_secs(60);
const CHILD_MARKER: &str = "BSP_MEMORY_WALKTHROUGH_CHILD";

#[test]
fn memory_returns_when_a_view_is_left() {
    if run_in_child("memory_returns_when_a_view_is_left") {
        return;
    }
    let world = World::new("memory");
    world.write_clips(&(1..=CLIPS).map(|id| Clip::new(id).real()).collect::<Vec<_>>());
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let mut curve = Curve::default();
    curve.measure(&mut stage, "library");
    let library = curve.at("library");
    let left = library + LEFT_ALLOWANCE;
    appear_under_the_pointer(&mut stage, &mut curve);
    rest_and_leave(&mut stage, &mut curve);
    open_viewer(&mut stage, 2);
    stage.harness.event(Event::PointerGone);
    stage.harness.key_press(Key::Space);
    curve.measure(&mut stage, "viewer playing");
    close_stage(&mut stage);
    curve.measure_left(&mut stage, "viewer closed");
    open_viewer(&mut stage, 3);
    stage.harness.event(Event::PointerGone);
    stage.harness.key_press(Key::E);
    stage.until("Trim's strip", |app| {
        let editor = app.stage.editor();
        editor.mode() == Mode::Trim && editor.held_strips() > 0
    });
    curve.measure(&mut stage, "trim");
    stage.harness.key_press(Key::Escape);
    stage.until("back in the Viewer", |app| app.stage.editor().mode() == Mode::Viewer);
    close_stage(&mut stage);
    curve.measure_left(&mut stage, "trim closed");
    open_viewer(&mut stage, 4);
    full_screen_and_back(&mut stage, &mut curve);
    close_stage(&mut stage);
    curve.measure_left(&mut stage, "full screen closed");
    stage.open(Page::Settings(Section::Recording));
    curve.measure(&mut stage, "settings");
    stage.open(Page::Library);
    curve.measure_left(&mut stage, "settings closed");
    for round in 0..ROUNDS {
        open_viewer(&mut stage, 1 + round % CLIPS);
        stage.harness.event(Event::PointerGone);
        close_stage(&mut stage);
    }
    curve.measure_left(&mut stage, "ten viewer rounds");
    println!("{curve}");
    let left_views = [
        "the window under a still pointer",
        "pointer left the card",
        "viewer closed",
        "trim closed",
        "full screen closed",
        "settings closed",
    ];
    for step in left_views {
        assert!(curve.at(step) <= left, "{step}: {curve}");
    }
    assert!(curve.at("ten viewer rounds") <= left, "the rounds keep nothing per clip: {curve}");
}

/// The window comes to lie under a pointer nobody moved (a start, or a window over it that goes):
/// Windows tells where the pointer is, once. The card under it opens no decoder, however long the
/// pointer stays, and the heap stays the library's (the shipped app's start peak).
fn appear_under_the_pointer(stage: &mut Stage, curve: &mut Curve) {
    let first = ClipId::from_u128(1);
    let card = stage.cards().into_iter().find(|(clip, _)| *clip == first).expect("card 1").1;
    let opens = stage.harness.state().stage.editor().player_opens();
    stage.harness.hover_at(card.center());
    // Two seconds of the harness's time, four times the wait of the hover preview.
    for _ in 0..STILL_FRAMES {
        stage.harness.step();
    }
    stage.settle();
    let app = stage.harness.state();
    assert!(app.stage.editor().clip().is_none(), "no clip loads ahead");
    assert_eq!(app.stage.editor().player_opens(), opens, "the editor opens no decoder");
    assert!(app.library.overlay().is_none(), "no overlay");
    assert_eq!(app.preview.clip(), None, "the preview opens no decoder");
    curve.measure_left(stage, "the window under a still pointer");
}

/// A rest on a card loads its clip ahead and plays its preview; the pointer leaving the card lets
/// both go, and the heap returns under the walkthrough's bound.
fn rest_and_leave(stage: &mut Stage, curve: &mut Curve) {
    let first = ClipId::from_u128(1);
    let card = stage.cards().into_iter().find(|(clip, _)| *clip == first).expect("card 1").1;
    stage.move_to(card.center());
    stage.until("the clip loaded ahead and its preview", |app| {
        let is_ahead = app.stage.editor().clip().is_some_and(|clip| clip.id == first);
        let is_previewed =
            app.library.overlay().is_some_and(|(clip, _, at)| clip == first && at.is_some());
        is_ahead && is_previewed
    });
    curve.measure(stage, "a rest on a card");
    stage.harness.event(Event::PointerGone);
    stage.settle();
    let app = stage.harness.state();
    assert!(app.stage.editor().clip().is_none(), "the clip loaded ahead lets go (UM-02)");
    assert!(app.library.overlay().is_none(), "the preview closes");
    curve.measure_left(stage, "pointer left the card");
}

/// The Viewer's button enters full screen, where the full-screen player stands over the clip with
/// its chrome and its strip; Escape leaves it for the Viewer. The full-screen player opens no
/// decoder of its own: its pictures are the strips and first frames the Viewer holds (US-02). The
/// pointer goes before Escape, so no preview of a neighbour takes the key.
fn full_screen_and_back(stage: &mut Stage, curve: &mut Curve) {
    let opens = stage.harness.state().stage.editor().player_opens();
    stage.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    stage.until("full screen with its strip", |app| {
        let editor = app.stage.editor();
        editor.is_fullscreen() && editor.held_strips() > 0
    });
    curve.measure(stage, "full screen");
    stage.harness.event(Event::PointerGone);
    stage.harness.key_press(Key::Escape);
    stage.until("the Viewer windowed again", |app| !app.stage.editor().is_fullscreen());
    let app = stage.harness.state();
    assert!(app.stage.is_open(), "Escape left full screen, not the Viewer");
    assert_eq!(app.stage.editor().player_opens(), opens, "full screen opens no decoder");
}

/// Escape closes the Viewer; the app settles on the library.
fn close_stage(stage: &mut Stage) {
    stage.harness.key_press(Key::Escape);
    stage.until("the stage closed", |app| !app.stage.is_open());
    stage.settle();
}

/// The heap's live bytes after each step.
#[derive(Default)]
struct Curve {
    points: Vec<(String, usize)>,
}

impl Curve {
    fn at(&self, step: &str) -> usize {
        self.points.iter().find(|(name, _)| name == step).map(|&(_, heap)| heap).expect(step)
    }

    /// The heap of a step that holds its memory (a view that shows, a clip that plays), the app
    /// settled.
    fn measure(&mut self, stage: &mut Stage, step: &str) {
        stage.settle();
        self.push(step, live_bytes());
    }

    /// The heap of a step that left a view, once what the view ran has ended ([`left_bytes`]);
    /// the walkthrough asserts it under its bound.
    fn measure_left(&mut self, stage: &mut Stage, step: &str) {
        let heap = left_bytes(stage);
        self.push(step, heap);
    }

    fn push(&mut self, step: &str, heap: usize) {
        println!("{} MB  {step}", megabytes(heap));
        self.points.push((step.to_owned(), heap));
    }
}

impl std::fmt::Display for Curve {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = String::from("\n=== Heap by step ===\n");
        for (step, heap) in &self.points {
            writeln!(text, "{:>8} MB  {step}", megabytes(*heap))?;
        }
        formatter.write_str(&text)
    }
}

#[expect(clippy::cast_precision_loss, reason = "a printed size in megabytes")]
fn megabytes(bytes: usize) -> String {
    format!("{:.2}", bytes as f64 / MB as f64)
}

/// The live bytes once a left view gave its memory back: the app settled, so its workers ended,
/// and every player decode thread ended; then the heap is read once.
fn left_bytes(stage: &mut Stage) -> usize {
    stage.settle();
    assert!(
        ui_player::test_support::decoders_ended(LEFT_GUARD),
        "a player's decode thread never ended"
    );
    live_bytes()
}

/// Runs the test `name` of this module again in a child process, alone, and returns true here
/// (the parent), which then has nothing left to do; returns false in that child, which runs the
/// test's body.
#[expect(clippy::disallowed_methods, reason = "a test, not the UI thread, waits for its child")]
fn run_in_child(name: &str) -> bool {
    if std::env::var_os("NEXTEST").is_some() || std::env::var_os(CHILD_MARKER).is_some() {
        return false;
    }
    // The test's path without the crate's name, as the test harness names it.
    let module = module_path!().split_once("::").map_or(module_path!(), |(_, path)| path);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{name}"), "--test-threads=1", "--nocapture"])
        .env(CHILD_MARKER, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    println!("{stdout}");
    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout.contains("1 passed"), "the child ran the test: {stdout}");
    true
}
