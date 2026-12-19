//! The stage around both pages: the Viewer's card and panel at three window sizes with the
//! picture as large as its panel allows and the toasts in its room, idle and playing repaints, a clip that does not play,
//! and what closing lets go of.

use bsp_model::time::TimeSpan;
use bsp_testkit::Watchdog;
use egui::{Key, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::open_folder_action;
use ui_editor::layout::{ASIDE, BOTTOM};
use ui_editor::{EditorAction, Labels, OpenClip};
use ui_player::{FailReason, PlayerState};
use ui_theme::test_support::{clip_check, repaint_sources};
use ui_theme::theme::tokens::viewer;
use ui_theme::toasts::WaysOut;

use crate::DEADLINE;
use crate::rig::{BOARD, Rig, Setup};

const VIEW: &str = "ui-player/src/player/view.rs";

#[test]
fn the_grid_holds_at_three_sizes_and_toasts_stand_in_the_pictures_room() {
    let _watchdog = Watchdog::new("three sizes", DEADLINE);
    for size in [vec2(1024.0, 700.0), BOARD, vec2(1920.0, 1080.0)] {
        let mut rig = Rig::new("sizes", size, Setup::labels(Labels::Off));
        rig.open_entry(rig.entry.clone());
        rig.harness.step();
        let places = rig.places();
        let picture = places.picture;
        let around = places.around;
        // 16:9 on whole points: the height may stand a fraction above the width's.
        assert!(picture.height() <= picture.width() * 9.0 / 16.0 + 1.0, "{size:?}: {picture:?}");
        assert!(around.card.contains_rect(picture) && around.card.contains_rect(places.bottom));
        let width = if size.x >= viewer::COMPACT_FROM { viewer::PANEL } else { ASIDE };
        assert_eq!(places.aside.width(), width);
        assert!(places.aside.right() < size.x);
        assert_eq!(places.aside.y_range(), around.card.y_range());
        assert!(places.bottom.height() >= BOTTOM, "{size:?}: the bottom panel's room");
        assert!(picture.bottom() < places.strip.top());
        // The fixture is 16:9: the clip fills the panel's width or height, and covers the panel
        // where only slivers would show beside it (`ui_player::fit`).
        let frame = rig.painted.lock().unwrap().rect.unwrap();
        let room = picture.shrink(1.0);
        let reach = room.expand(ui_player::SLIVER);
        assert!(reach.contains_rect(frame), "{size:?}: {frame:?} in {room:?}");
        let fills = (frame.width() - room.width()).abs() < 1.0
            || (frame.height() - room.height()).abs() < 1.0;
        assert!(fills, "{size:?}: as large as fits: {frame:?} in {room:?}");

        let folder = rig.dir.path().to_path_buf();
        let now = rig.harness.ctx.input(|input| input.time);
        let ways = WaysOut::new(open_folder_action(folder));
        let toasts = &mut rig.harness.state_mut().toasts;
        toasts.error(now, "The clip folder is locked by another program.", ways);
        rig.harness.run_steps(2);
        let toast = rig.shell().toast_rect;
        assert!(toast.is_positive(), "{size:?}: the toast stands");
        for part in [places.aside, places.bottom] {
            assert!(!toast.intersects(part), "{size:?}: {toast:?} over {part:?}");
        }
        let found = clip_check::inspect(&mut rig.harness);
        assert!(found.is_empty(), "{size:?}: {found:#?}");
    }
}

#[test]
fn idle_frames_ask_for_nothing_and_playing_asks_only_for_the_video() {
    let _watchdog = Watchdog::new("repaints", DEADLINE);
    let mut rig = Rig::open("repaints", Labels::Off);
    rig.harness.run_steps(2);
    assert_eq!(repaint_sources(&rig.harness.ctx), Vec::<String>::new(), "idle");

    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing);
    rig.started();
    for _ in 0..3 {
        rig.clock.advance(TimeSpan::from_millis(34));
        // egui reports a pass's repaint causes once the next pass has begun.
        rig.harness.run_steps(2);
        let sources = repaint_sources(&rig.harness.ctx);
        assert!(!sources.is_empty(), "playing asks for the next frame");
        assert!(
            sources.iter().all(|source| source.replace('\\', "/").contains(VIEW)),
            "{sources:?}"
        );
    }
}

#[test]
fn a_missing_file_is_a_state_with_its_reason_and_its_folder() {
    let _watchdog = Watchdog::new("missing file", DEADLINE);
    let mut rig = Rig::new("missing", BOARD, Setup::labels(Labels::Off));
    std::fs::remove_file(rig.clip_path()).unwrap();
    let clip = OpenClip {
        entry: rig.entry.clone(),
        title: "Mirage".to_owned(),
        previous: None,
        next: None,
        place: None,
    };
    rig.editor().open(clip);
    rig.settle("the failed state", |shell| {
        matches!(shell.editor().player().state(), PlayerState::Failed(_))
    });
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("This clip does not play").is_some());
    assert!(
        rig.harness.query_by_label(FailReason::Missing.sentence()).is_some(),
        "the real reason"
    );
    rig.harness.get_by_label("Open folder").click();
    rig.harness.step();
    let folder = rig.clip_path().parent().unwrap().to_path_buf();
    assert!(rig.took(|action| *action == EditorAction::OpenFolder(folder.clone())));
    // Nothing can be saved from it: Trim's button stays, greyed.
    rig.press(Key::E);
    rig.harness.step();
    let save_new = rig.harness.get_by_label("Save as new clip");
    assert!(save_new.accesskit_node().is_disabled());
}

#[test]
fn closing_lets_go_of_the_player_and_the_strips() {
    let _watchdog = Watchdog::new("close", DEADLINE);
    let mut rig = Rig::open("close", Labels::Off);
    let editor = rig.shell().editor();
    assert_eq!((editor.held_strips(), editor.held_strip_cells()), (1, 16), "one strip of 16");
    rig.editor().close();
    rig.harness.step();
    let editor = rig.shell().editor();
    assert_eq!((editor.player().state(), editor.held_strips()), (PlayerState::Empty, 0));
    assert_eq!(editor.held_strip_cells(), 0, "every cell texture went");
    assert!(editor.clip().is_none(), "the clip went");
    assert_eq!(rig.painted.lock().unwrap().releases, 1, "the GL objects went at the next paint");
}
