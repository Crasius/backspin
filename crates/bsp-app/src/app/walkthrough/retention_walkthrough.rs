//! Retention at start: once the library's first scan is in and no game runs, auto clips older
//! than the age limit and the oldest ones over the budget are deleted for good; manual clips and
//! favourites stay. While the recorder reports a game the pass waits, and it runs a delay after
//! the game's end. The activity log says what went and why, the library
//! reads its folder again, and nothing toasts (UW-02).

use bsp_model::clip::ClipKind;
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_model::units::ByteSize;

use super::{Clip, World};
use crate::app::App;

fn ids(app: &App) -> Vec<u128> {
    let mut ids: Vec<u128> = app.library.entries().iter().map(|entry| entry.id.as_u128()).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn retention_waits_while_a_game_runs_then_moves_old_and_over_budget_auto_clips() {
    let world = World::new("retention");
    let mut settings = Settings::default();
    // Two of the synthetic videos (16 bytes each).
    settings.storage.auto_clip_budget = ByteSize::from_bytes(32);
    settings.storage.max_age_days = Some(30);
    world.write_settings(&settings);
    let auto = |id| Clip::new(id).kind(ClipKind::Auto);
    world.write_clips(&[
        auto(1),
        auto(2),
        auto(3),
        auto(4),
        auto(5).days_ago(40),
        Clip::new(6).days_ago(40),
        auto(7).days_ago(40).favourite(),
    ]);
    // The fake recorder reports the replay buffer on in CS2.
    world.recorder.serve();
    let mut stage = world.start();
    stage.until("the first scan and the recorder's game", |app| {
        app.retention.is_held() && app.link.status().is_some() && ids(app).len() == 7
    });
    // 20 s of frames (0.25 s of input time each), twice the delay: the game holds it.
    for _ in 0..80 {
        stage.harness.step();
    }
    assert!(stage.harness.state().retention.is_held(), "nothing runs while the game runs");
    assert_eq!(ids(stage.harness.state()).len(), 7);
    stage.world.recorder.set_status(RecorderState::WaitingForGame, Vec::new());
    stage.until("the recorder to report no game", |app| {
        app.link.status().is_some_and(|status| status.state.game().is_none())
    });
    assert!(stage.harness.state().retention.is_held(), "the delay after the game holds it");
    stage.until("retention to finish", |app| !app.retention.is_pending() && ids(app).len() == 4);
    stage.settle();
    assert_eq!(ids(stage.harness.state()), [1, 2, 6, 7], "the manual clip and the favourite stay");
    let videos = stage.world.scratch.paths().clips_dir().join("cs2");
    for gone in [3, 4, 5] {
        assert!(!videos.join(format!("cs2 clip {gone}.mp4")).exists(), "clip {gone} went");
    }
    let app = stage.harness.state();
    let log: Vec<&str> =
        app.settings.activity().newest_first().map(|entry| entry.text.as_str()).collect();
    let line = "Retention deleted 3 clips (48\u{a0}B): 1 older than 30\u{a0}days, 2 over their storage budget.";
    assert!(log.contains(&line), "{log:?}");
    assert!(app.toasts.is_empty(), "the user did not ask, so nothing toasts (UW-02)");
    stage.check_frame();
    stage.audit("library after retention");
}
