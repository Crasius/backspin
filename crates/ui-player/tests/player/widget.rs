use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bsp_media::test_support::{TempDir, frames, write_clip};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use bsp_testkit::Watchdog;
use egui::ViewportId;
use ui_theme::test_support::{asked_from, repaint_sources};

use crate::support::Rig;

const DEADLINE: Duration = Duration::from_secs(120);
const VIEW: &str = "ui-player/src/player/view.rs";

/// The delay of the repaint the last pass asked for.
fn repaint_delay(rig: &Rig) -> Duration {
    rig.harness.output().viewport_output[&ViewportId::ROOT].repaint_delay
}

#[test]
fn the_widget_repaints_only_while_playing_and_shows_the_frame_in_the_clips_aspect() {
    let _watchdog = Watchdog::new("widget", DEADLINE);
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
    // A slower display sets the longest wait: 20 Hz. Whether frame 2 is queued yet depends on the
    // decode thread: queued, the wait ends when it is due (33 ms on); not yet, it is one 20 Hz
    // refresh.
    ui_player::set_display_hz(&rig.harness.ctx, 20.0);
    rig.clock.advance(frames(1));
    rig.settle_on(1);
    rig.harness.step();
    let delay = repaint_delay(&rig);
    assert!(delay > Duration::ZERO && delay <= Duration::from_millis(50), "{delay:?}");

    // Paused again: quiet once more, whatever the clock does.
    rig.player().pause();
    rig.harness.step();
    rig.clock.advance(TimeSpan::from_secs(1));
    rig.harness.step();
    assert!(!asked_from(&rig.harness.ctx, VIEW), "{:?}", repaint_sources(&rig.harness.ctx));

    // Closing releases the surface at the next paint.
    rig.player().close();
    rig.harness.step();
    assert_eq!(rig.painted.lock().unwrap().releases, 1);
}

/// The releases the surface was asked for, and those it was asked for again.
fn releases(rig: &Rig) -> (usize, usize) {
    let painted = rig.painted.lock().unwrap();
    (painted.releases, painted.repeats)
}

/// Regression: egui drops the shapes of a pass it discards and runs the UI again. The player handed
/// its release to the discarded pass and forgot it, so the renderer, its GL interop and NVDEC's
/// CUDA context stayed until the next clip was drawn and closed. The pass that follows in the same
/// frame asks again, whether the discard was asked for before the player was shown (a height above
/// it that starts to ease) or after it.
#[test]
fn a_release_handed_to_a_discarded_pass_is_asked_for_again_in_the_painted_one() {
    let _watchdog = Watchdog::new("discarded release", DEADLINE);
    let dir = TempDir::new("discarded-release");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    let (early, late) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let discard_once = |flag: &Arc<AtomicBool>| -> egui::plugin::ContextCallback {
        let flag = Arc::clone(flag);
        Arc::new(move |ui: &mut egui::Ui| {
            if flag.swap(false, Ordering::SeqCst) {
                ui.ctx().request_discard("the test discards this pass");
            }
        })
    };
    rig.harness.ctx.on_begin_pass("discard before the player", discard_once(&early));
    rig.harness.ctx.on_end_pass("discard after the player", discard_once(&late));
    for (flag, when) in [(&early, "before"), (&late, "after")] {
        let (released, repeated) = releases(&rig);
        // The recording surface keeps its picture, so every close owes a release.
        rig.player().close();
        flag.store(true, Ordering::SeqCst);
        rig.harness.step();
        let asked = (released + 1, repeated + 1);
        assert_eq!(releases(&rig), asked, "a discard asked for {when} the player was shown");
        rig.harness.step();
        assert_eq!(releases(&rig), asked, "the next frame asks for nothing more");
    }
    let (released, repeated) = releases(&rig);
    rig.player().close();
    rig.harness.step();
    assert_eq!(releases(&rig), (released + 1, repeated), "a painted pass is asked once");
}
