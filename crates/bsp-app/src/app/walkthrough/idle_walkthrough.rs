//! What a window does that draws nothing: an idle one asks for no frame (UR-04), a minimized one takes
//! the recorder's news in its logic passes without asking for a frame to draw them, and one behind a
//! game makes no pictures of clips off screen.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use egui::{RawInput, ViewportId, ViewportInfo};
use ui_theme::test_support::repaint_sources;

use super::recorder::buffering;
use super::{Stage, World, clips};
use crate::app::App;
use crate::app::nav::{Page, Section};
use crate::app::retention::game_may_run;

fn started(name: &str) -> Stage {
    let world = World::new(name);
    world.write_clips(&clips::rounds(1..=12));
    world.recorder.serve();
    let mut stage = world.start();
    stage.settle();
    stage
}

#[test]
fn an_idle_window_asks_for_no_frame() {
    let mut stage = started("idle");
    stage.harness.step();
    assert_eq!(repaint_sources(&stage.harness.ctx), Vec::<String>::new(), "on the library");
    for page in [Page::Settings(Section::Games), Page::Settings(Section::Recording)] {
        stage.open(page);
        stage.harness.step();
        assert_eq!(repaint_sources(&stage.harness.ctx), Vec::<String>::new(), "on {page:?}");
    }
    stage.check_frame();
    stage.audit("Recording while idle");
}

/// The input of a pass while the window is behind another one, or minimized: the loop runs only the
/// logic then.
fn behind(minimized: bool) -> RawInput {
    let info = ViewportInfo {
        minimized: Some(minimized),
        focused: Some(false),
        ..ViewportInfo::default()
    };
    RawInput {
        viewport_id: ViewportId::ROOT,
        viewports: std::iter::once((ViewportId::ROOT, info)).collect(),
        focused: false,
        ..RawInput::default()
    }
}

/// One logic pass of the window behind another one, or `minimized`; whether it asked for another frame.
fn logic_pass(stage: &mut Stage, minimized: bool) -> bool {
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    let _output = ctx.run_logic(&behind(minimized), |ctx| app.every_pass(ctx));
    ctx.has_requested_repaint()
}

#[test]
fn a_minimized_window_takes_the_news_without_asking_for_a_frame() {
    let mut stage = started("minimized");
    let idle = RecorderState::Idle { game: GameId::new("cs2") };
    stage.world.recorder.set_status(idle.clone(), Vec::new());
    // The link wakes the app with news it shows: a logic pass follows each wake.
    let shows = |app: &App| app.link.status().is_some_and(|status| status.state == idle);
    while !shows(stage.harness.state()) {
        stage.wait();
        stage.wakes.drain();
        logic_pass(&mut stage, true);
    }
    assert!(!logic_pass(&mut stage, true), "the news asked for no frame to draw it");
    assert_eq!(stage.state_line(), "Counter-Strike 2, replay buffer off", "the words are ready");
    // Back on screen, the first frame draws them.
    stage.settle();
    stage.check_frame();
    stage.audit("library after the news of a minimized window");
}

/// Regression (review of 30 December): a game began in front of the window. No frame told the pictures of
/// clips off screen to rest, so all of them were made on the card the game draws with.
#[test]
fn behind_a_game_no_picture_of_a_clip_off_screen_is_made() {
    let world = World::new("behind-a-game");
    world.write_clips(&clips::rounds(1..=60));
    world.recorder.serve();
    world.recorder.set_status(buffering(), Vec::new());
    let mut parts = world.parts();
    let (asks, asked) = mpsc::channel();
    let (goes, go) = mpsc::channel::<()>();
    let (asks, go) = (Mutex::new(asks), Mutex::new(go));
    let (made, holds) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let plain = Arc::clone(&parts.pictures);
    parts.pictures = {
        let (made, holds) = (Arc::clone(&made), Arc::clone(&holds));
        Arc::new(move |video: &Path, moment, width| {
            made.fetch_add(1, Ordering::SeqCst);
            if holds.load(Ordering::SeqCst) {
                asks.lock().unwrap_or_else(PoisonError::into_inner).send(()).unwrap();
                // Once the other end is gone, none waits any more.
                let _goes_on = go.lock().unwrap_or_else(PoisonError::into_inner).recv();
            }
            plain(video, moment, width)
        })
    };
    let mut stage = world.start_with(parts);
    stage.settle();
    let of_cards = made.load(Ordering::SeqCst);
    assert!((1..60).contains(&of_cards), "{of_cards}");

    // The game ends, and the first clip off screen is at its picture when the next one begins.
    holds.store(true, Ordering::SeqCst);
    stage.world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    stage.run_just_until(|stage| !game_may_run(&stage.harness.state().link));
    asked.recv().unwrap();
    stage.world.recorder.set_status(buffering(), Vec::new());
    while !game_may_run(&stage.harness.state().link) {
        stage.wait();
        stage.wakes.drain();
        logic_pass(&mut stage, false);
    }
    drop(goes);
    stage.harness.state().background.wait_idle();
    assert_eq!(made.load(Ordering::SeqCst), of_cards + 1);
}
