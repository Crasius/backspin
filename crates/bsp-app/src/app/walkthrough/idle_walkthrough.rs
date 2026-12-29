//! What asks for frames: an idle window asks for none (UR-04), and a minimized one takes the
//! recorder's news in its logic passes without asking for a frame to draw them.

use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use egui::{RawInput, ViewportId, ViewportInfo};
use ui_theme::test_support::repaint_sources;

use super::{Stage, World, clips};
use crate::app::App;
use crate::app::nav::{Page, Section};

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

/// The input of a pass while the window is minimized: eframe runs only the logic then.
fn minimized() -> RawInput {
    let info =
        ViewportInfo { minimized: Some(true), focused: Some(false), ..ViewportInfo::default() };
    RawInput {
        viewport_id: ViewportId::ROOT,
        viewports: std::iter::once((ViewportId::ROOT, info)).collect(),
        focused: false,
        ..RawInput::default()
    }
}

/// One logic pass of the minimized window; whether it asked for another frame.
fn logic_pass(stage: &mut Stage) -> bool {
    let ctx = stage.harness.ctx.clone();
    let app: &mut App = stage.harness.state_mut();
    let _output = ctx.run_logic(&minimized(), |ctx| app.every_pass(ctx));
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
        logic_pass(&mut stage);
    }
    assert!(!logic_pass(&mut stage), "the news asked for no frame to draw it");
    assert_eq!(stage.state_line(), "Counter-Strike 2, replay buffer off", "the words are ready");
    // Back on screen, the first frame draws them.
    stage.settle();
    stage.check_frame();
    stage.audit("library after the news of a minimized window");
}

#[test]
fn a_minimized_window_gives_its_memory_back_once() {
    let stage = started("memory");
    let ctx = &stage.harness.ctx;
    let mut watch = crate::app::ui_state::WindowWatch::new(None);
    let mut pass = |input: &RawInput| {
        let mut went_down = false;
        let _output = ctx.run_logic(input, |ctx| went_down = watch.went_down(ctx));
        went_down
    };
    let up = RawInput::default();
    let passes = [&up, &minimized(), &minimized(), &up, &minimized()].map(&mut pass);
    assert_eq!(passes, [false, true, false, false, true]);
    assert!(crate::platform::give_memory_back());
}
