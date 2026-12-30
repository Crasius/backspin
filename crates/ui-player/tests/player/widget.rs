use std::time::Duration;

use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use egui::ViewportId;
use ui_theme::test_support::{asked_from, repaint_sources};

use crate::support::Rig;

const VIEW: &str = "ui-player/src/player/view.rs";

/// The delay of the repaint the last pass asked for.
fn repaint_delay(rig: &Rig) -> Duration {
    rig.harness.output().viewport_output[&ViewportId::ROOT].repaint_delay
}

#[test]
fn the_widget_repaints_only_while_playing_and_shows_the_frame_in_the_clips_aspect() {
    let dir = TempDir::new("widget");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::new(egui::vec2(900.0, 300.0));
    rig.player().open(&path);
    rig.settle("the first frame", |player| player.shown().is_some());

    // Paused: a quiet pass asks for nothing.
    rig.harness.step();
    assert!(
        repaint_sources(&rig.harness.ctx).is_empty(),
        "{:?}",
        repaint_sources(&rig.harness.ctx)
    );
    // The frame keeps the clip's 16:9 inside the wide rect, centred, never outside it.
    let (rect, given) = {
        let painted = rig.painted.lock().unwrap();
        (painted.rect.unwrap(), painted.given.unwrap())
    };
    assert!((rect.width() / rect.height() - 16.0 / 9.0).abs() < 0.01, "{rect:?}");
    assert!(given.contains_rect(rect) && (rect.center() - given.center()).length() < 0.5);
    assert!(
        (rect.height() - given.height()).abs() < 0.5,
        "as large as fits: {rect:?} in {given:?}"
    );

    // Playing: the player asks for the next frame, at most one 30 fps frame later. egui reports a
    // pass's repaint causes once the next pass has begun, so the check looks one pass back.
    rig.play();
    rig.harness.step();
    let delay = repaint_delay(&rig);
    rig.harness.step();
    assert!(asked_from(&rig.harness.ctx, VIEW), "{:?}", repaint_sources(&rig.harness.ctx));
    assert!(delay > Duration::ZERO && delay <= Duration::from_micros(33_334), "{delay:?}");

    // Paused again: quiet once more, whatever the clock does.
    rig.player().pause();
    rig.harness.step();
    rig.clock.advance(TimeSpan::from_secs(1));
    rig.harness.step();
    assert!(!asked_from(&rig.harness.ctx, VIEW), "{:?}", repaint_sources(&rig.harness.ctx));

    // Closing takes the picture away at once.
    let clears = |rig: &Rig| rig.painted.lock().unwrap().clears;
    assert_eq!(clears(&rig), 0);
    rig.player().close();
    assert_eq!(clears(&rig), 1);
}
