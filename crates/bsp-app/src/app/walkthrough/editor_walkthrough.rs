//! Trim in the app: a click on a card opens the clip in the Viewer as the page over the window,
//! with the library standing behind it where it was while the page reveals (UL-10), and E opens
//! Trim on it; I and O set the frames on screen, "Save as new clip" writes the kept part as a new
//! clip whose card joins the library, and "Trim this clip" cuts the clip's own file after its
//! question and the library lists the shorter clip. Escape returns to the library as it was left, a
//! page's key closes the stage on the way (UI-13) and keeps the unsaved points (UW-07), a close of
//! the minimized window waits for a running save, a paused clip in Trim asks for no frame, and the
//! listening level and the speed come back after a restart.

use std::sync::{Arc, Mutex};

use bsp_media::test_support::frames;
use bsp_model::clip::ClipKind;
use bsp_model::ids::ClipId;
use bsp_store::json_file;
use egui::{Key, Modifiers, RawInput, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use egui_kittest::kittest::Queryable;
use ui_editor::{Mode, Playback};
use ui_player::{PlayerState, Speed};
use ui_theme::test_support::repaint_sources;
use ui_theme::theme::{motion, tokens};

use super::{Clip, Stage, WINDOW, World, clips};
use crate::app::App;
use crate::app::nav::{Page, Section};
use crate::app::ui_state::UiState;

/// Clicks the card of round `id`, waits until the viewer shows its first frame, and opens Trim on
/// it with E.
pub(super) fn open(stage: &mut Stage, id: u128) {
    super::viewer_walkthrough::open_viewer(stage, id);
    stage.harness.key_press(Key::E);
    let edits = |app: &App| {
        let editor = app.stage.editor();
        editor.mode() == Mode::Trim && editor.held_strips() > 0
    };
    stage.until("Trim's strip", edits);
    stage.settle();
}

/// Runs frames until frame `index` is on screen.
fn settle_on(stage: &mut Stage, index: usize) {
    let on = |app: &App| app.stage.editor().player().shown().is_some_and(|s| s.index == index);
    stage.until(&format!("frame {index}"), on);
}

/// Sets the in point at frame 0 and the out point at frame 30.
pub(super) fn trim_to_30(stage: &mut Stage) {
    stage.harness.key_press(Key::I);
    stage.harness.step();
    stage.harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    settle_on(stage, 30);
    stage.harness.key_press(Key::O);
    stage.harness.step();
}

/// Presses "Save as new clip" and runs one frame: the lossless write starts.
fn save_as_new_clip(stage: &mut Stage) {
    stage.harness.get_by_role_and_label(egui::accesskit::Role::Button, "Save as new clip").click();
    stage.harness.step();
}

#[test]
fn trim_cuts_the_clip_and_a_new_clip_joins_the_library() {
    let world = World::new("editor-save");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2)]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    let row = stage.caption_buttons();
    assert!(!stage.has_transport(), "no player bar under the library");
    open(&mut stage, 1);
    assert!(!stage.has_frame(Page::Library), "the stage's page hides the library");
    assert!(stage.has_transport(), "Trim's own transport");
    assert_eq!(stage.caption_buttons(), row, "the caption buttons stay where they were");
    assert_eq!(stage.harness.state().stage.editor().frame_count(), Some(90));
    stage.check_frame();
    for _ in 0..10 {
        stage.harness.key_press(Key::Period);
        stage.harness.step();
    }
    settle_on(&mut stage, 10);
    stage.harness.key_press(Key::I);
    stage.harness.step();
    stage.harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    settle_on(&mut stage, 40);
    stage.harness.key_press(Key::O);
    stage.harness.step();
    let trim = stage.harness.state().stage.editor().trim();
    assert_eq!(trim, Some((frames(10), frames(40))), "the frames on screen");
    save_as_new_clip(&mut stage);
    stage.until("the new clip", |app| !app.stage.editor().is_busy());
    stage.settle();
    stage.audit("Trim after Save as new clip");
    // "Trim this clip" asks, cuts the clip's own file and goes back to the Viewer, which Escape
    // closes.
    let button = egui::accesskit::Role::Button;
    stage.harness.get_by_role_and_label(button, "Trim this clip").click();
    stage.settle();
    stage.audit("Trim's question");
    stage.harness.get_by_role_and_label(button, "Trim clip").click();
    stage.harness.step();
    stage.until("the cut", |app| {
        !app.stage.editor().is_busy() && app.stage.editor().frame_count() == Some(31)
    });
    stage.settle();
    assert_eq!(stage.harness.state().stage.editor().mode(), Mode::Viewer, "back in the Viewer");
    let app = stage.harness.state();
    let listed = app.library.entry(ClipId::from_u128(1)).expect("the clip keeps its id");
    assert_eq!(listed.sidecar.trim, None, "no trim in a sidecar");
    let cut = bsp_media::probe(&listed.video_path).unwrap();
    assert_eq!((cut.frames, cut.duration), (31, listed.sidecar.duration), "the library lists it");
    stage.harness.key_press(Key::Escape);
    stage.until("the export in the library", |app| {
        !app.stage.is_open() && app.library.entries().len() == 3
    });
    stage.settle();
    let app = stage.harness.state();
    let export = app.library.entries().iter().find(|entry| entry.sidecar.kind == ClipKind::Export);
    let export = export.expect("the trimmed clip is in the library");
    assert_eq!(export.sidecar.source_clip, Some(ClipId::from_u128(1)));
    assert_eq!(bsp_media::probe(&export.video_path).unwrap().frames, 31, "frames 10 to 40");
    assert!(stage.cards().iter().any(|(clip, _)| *clip == export.id), "its card shows");
    assert!(stage.has_frame(Page::Library) && !stage.has_transport(), "the library is back");
    stage.check_frame();
    stage.audit("library with the export");
}

#[test]
fn the_stage_reveals_over_a_page_that_stands_still_and_escape_returns_to_it() {
    let world = World::new("editor-back");
    let mut rounds = clips::rounds(1..=40);
    for clip in &mut rounds[8..12] {
        clip.is_real = true;
    }
    world.write_clips(&rounds);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    for _ in 0..3 {
        stage.harness.get_by_label_contains("Round 5,").scroll_down();
        stage.harness.run();
    }
    stage.settle();
    let (library, focused) = (stage.cards(), stage.focus());
    motion::set_reduced(&stage.harness.ctx, false);
    stage.harness.get_by_label_contains("Round 10,").click();
    stage.harness.step();
    stage.harness.step();
    assert!(stage.harness.state().stage.is_open(), "the Viewer opens at once");
    assert!(stage.has_frame(Page::Library), "while it reveals, the library stands behind it");
    assert_eq!(stage.cards(), library, "and the page behind it does not reflow (UL-10)");
    // With motion on the recorder's dot breathes, so the app would never settle.
    motion::set_reduced(&stage.harness.ctx, true);
    super::viewer_walkthrough::viewer_shown(&mut stage);
    assert!(stage.has_frame(Page::Library), "the Viewer stands over the library");
    assert_eq!(stage.harness.state().history.current(), Page::Library, "no history entry");
    stage.check_frame();
    // Off the cards: a pointer resting on the card again would load its clip ahead (US-01).
    stage.harness.hover_at(egui::pos2(WINDOW.x / 2.0, tokens::SPACE_L));
    stage.harness.key_press(Key::Escape);
    stage.settle();
    let app = stage.harness.state();
    assert!(!app.stage.is_open(), "Escape closes the Viewer");
    assert_eq!(app.stage.editor().player().state(), PlayerState::Empty, "its clip let go");
    assert_eq!(stage.cards(), library, "the same cards in the same places");
    assert_eq!(stage.focus(), focused, "the focus the library had");
    open(&mut stage, 10);
    stage.harness.hover_at(egui::pos2(WINDOW.x / 2.0, tokens::SPACE_L));
    stage.harness.key_press_modifiers(Modifiers::ALT, Key::ArrowLeft);
    stage.settle();
    assert!(!stage.harness.state().stage.is_open(), "Back closes Trim too");
    assert_eq!(stage.cards(), library, "and returns to the same cards");
    assert_eq!(stage.focus(), focused, "with the same focus");
    stage.audit("library after Escape from the Viewer and Back from Trim");
}

#[test]
fn a_destinations_key_closes_trim_and_keeps_the_unsaved_points() {
    let world = World::new("editor-leave");
    world.write_clips(&[Clip::new(1).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open(&mut stage, 1);
    trim_to_30(&mut stage);
    let trim = stage.harness.state().stage.editor().trim();
    assert_eq!(trim, Some((frames(0), frames(30))));
    stage.audit("Trim with unsaved points");
    stage.harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    stage.settle();
    let app = stage.harness.state();
    let settings = Page::Settings(Section::Recording);
    assert_eq!(app.history.current(), settings, "Ctrl+, opens Settings");
    assert!(!app.stage.is_open() && app.stage.editor().clip().is_none(), "Trim closed");
    assert!(stage.has_frame(settings) && !stage.has_transport());
    stage.check_frame();
    stage.open(Page::Library);
    open(&mut stage, 1);
    let kept = stage.harness.state().stage.editor().trim();
    assert_eq!(kept, trim, "the points the user set and left (UW-07)");
}

/// The input of a logic pass of the minimized window that the user closes from the taskbar: the loop
/// runs only the logic then.
fn closed_while_minimized() -> RawInput {
    minimized(vec![ViewportEvent::Close])
}

fn minimized(events: Vec<ViewportEvent>) -> RawInput {
    let info = ViewportInfo {
        minimized: Some(true),
        focused: Some(false),
        events,
        ..ViewportInfo::default()
    };
    RawInput {
        viewport_id: ViewportId::ROOT,
        viewports: std::iter::once((ViewportId::ROOT, info)).collect(),
        focused: false,
        ..RawInput::default()
    }
}

/// Keeps every worker of the app busy until the returned sender is dropped, so a job started
/// meanwhile stays queued.
fn hold_workers(stage: &Stage) -> std::sync::mpsc::Sender<()> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = Arc::new(Mutex::new(released));
    let spawner = stage.harness.state().background.spawner();
    for _ in 0..ui_base::runtime::WORKER_THREADS {
        let released = Arc::clone(&released);
        spawner.spawn(move || {
            // Ends when the sender is dropped.
            let _released = released.lock().unwrap().recv();
        });
    }
    release
}

#[test]
fn a_close_of_the_minimized_window_waits_for_the_running_save() {
    let world = World::new("editor-close");
    world.write_clips(&[Clip::new(1).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open(&mut stage, 1);
    trim_to_30(&mut stage);
    let release = hold_workers(&stage);
    save_as_new_clip(&mut stage);
    assert!(stage.harness.state().stage.editor().is_busy(), "the save waits for a worker");
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    let output = ctx.run_logic(&closed_while_minimized(), |ctx| app.every_pass(ctx));
    let commands = &output.viewport_commands[&ViewportId::ROOT];
    assert!(commands.contains(&ViewportCommand::CancelClose), "the window stays: {commands:?}");
    let drawn = commands.contains(&ViewportCommand::RequestPaintWhileHidden);
    assert!(drawn, "and is drawn while minimized, so the stage takes the save: {commands:?}");
    assert!(!stage.harness.state().stage.is_open(), "Trim closed on the way");
    // The window rests while the save runs: only the save's end wakes it.
    let rests = (0..16).any(|_| {
        stage.harness.step();
        let output = &stage.harness.output().viewport_output[&ViewportId::ROOT];
        output.repaint_delay >= std::time::Duration::from_secs(1)
    });
    assert!(rests, "no frame after frame while it waits: {:?}", repaint_sources(&ctx));
    let still = |stage: &mut Stage| {
        let app: &mut App = stage.harness.state_mut();
        let output = ctx.run_logic(&minimized(Vec::new()), |ctx| app.every_pass(ctx));
        output.viewport_commands.get(&ViewportId::ROOT).cloned().unwrap_or_default()
    };
    let asks = [ViewportCommand::RequestPaintWhileHidden];
    assert_eq!(still(&mut stage), asks, "each wake of the minimized window gets one drawn pass");
    assert_eq!(still(&mut stage), [], "and asks for it once");
    drop(release);
    stage.until("the save", |app| !app.stage.editor().is_busy());
    let commands = &stage.harness.output().viewport_output[&ViewportId::ROOT].commands;
    assert!(commands.contains(&ViewportCommand::Close), "it goes once saved: {commands:?}");
    stage.audit("library after a close waited for the save");
}

#[test]
fn a_paused_clip_in_trim_asks_for_no_frame() {
    let world = World::new("editor-idle");
    world.write_clips(&[Clip::new(1).real()]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open(&mut stage, 1);
    stage.harness.step();
    assert_eq!(repaint_sources(&stage.harness.ctx), Vec::<String>::new());
    stage.check_frame();
    stage.audit("Trim with a paused clip");
}

/// The listening level and the speed are the user's, not the clip's: they go to the UI state file
/// when they change and come back with the next start, never in `settings.json`.
#[test]
fn the_listening_level_and_the_speed_come_back_after_a_restart() {
    let world = World::new("editor-playback");
    world.write_clips(&[Clip::new(1).real(), Clip::new(2)]);
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    open(&mut stage, 1);
    // Down twice, M, ">": 90 %, muted, 1.25 times.
    for key in [Key::ArrowDown, Key::ArrowDown, Key::M] {
        stage.harness.key_press(key);
        stage.harness.step();
    }
    stage.harness.event(egui::Event::Text(">".to_owned()));
    stage.harness.step();
    let speed = Speed::from_percent(125).unwrap();
    let wanted = Playback { volume: 0.9, muted: true, speed, ..Playback::default() };
    let near = move |playback: Playback| {
        (playback.volume - wanted.volume).abs() < 1e-5
            && (playback.muted, playback.speed) == (wanted.muted, wanted.speed)
    };
    assert!(near(stage.harness.state().stage.editor().playback()));
    let file = stage.world.scratch.paths().ui_state_file();
    stage.until("the UI state file", |_| {
        near(json_file::load_json::<UiState>(&file).value.playback)
    });
    stage.settle();
    let settings = std::fs::read_to_string(stage.world.scratch.paths().settings_file());
    assert!(settings.is_err() || !settings.unwrap().contains("speed"), "not the settings");

    let mut stage = stage.into_world().start();
    stage.settle();
    let editor = stage.harness.state().stage.editor();
    assert!(near(editor.playback()), "back after the restart: {:?}", editor.playback());
    open(&mut stage, 1);
    let player = stage.harness.state().stage.editor().player();
    assert!(player.listening().muted && player.speed() == wanted.speed, "and on the clip");
    stage.audit("Trim after a restart with a kept speed");
}
