//! The full-screen shots (rule ui, Acceptance): the full-screen player at 1920 by 1080 with the
//! sample clip (`shots::board_at`) in each state: the chrome shown, the strip's hover card, the
//! Moments and Sound popups, the next clip's preview card, the keys sheet, at rest, the delete
//! dialog, Trim and the end card; and at 2560 by 1080 the ambient fill beside the picture. Each is
//! also a walkthrough that pins a few of the chrome's rects at their values, so the geometry holds
//! without the pictures.
//!
//! With `BSP_SHOTS` set, `ui_theme::test_support::shots` writes the PNGs as `full-<state>`. Trim
//! and the ambient fill prove nothing beyond their picture (`full` proves Trim in full screen), so
//! they run only on request (`--ignored`) with `BSP_SHOTS` set.

use bsp_media::test_support::{TempDir, frames};
use bsp_model::clip::Trim;
use bsp_model::time::TimeSpan;
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Key, Rect, Vec2, vec2};
use egui_kittest::kittest::Queryable;
use ui_editor::Mode;
use ui_player::PlayerState;
use ui_theme::test_support::shots;

use crate::DEADLINE;
use crate::fixture;
use crate::rig::Rig;
use crate::shots as boards;

/// The full-screen shots' screen and the wide screen of the ambient fill.
const SCREEN: Vec2 = Vec2::new(1920.0, 1080.0);
const WIDE: Vec2 = Vec2::new(2560.0, 1080.0);
/// The sample clip's last frame.
const LAST: usize = fixture::BOARD_FRAMES - 1;

/// The sample clip in the Viewer on a screen of `size` with `trim` saved, at the shots' playhead,
/// in full screen with the pointer on the picture.
fn full_board(name: &str, trim: Option<Trim>, size: Vec2) -> (Rig, TempDir) {
    let (mut rig, cold) =
        boards::board_at(name, (Mode::Viewer, trim), fixture::BOARD_KINDS, (size, 0.0));
    boards::to_the_boards_playhead(&mut rig);
    enter(&mut rig);
    (rig, cold)
}

/// Enters full screen with the Viewer's button and puts the pointer on the picture.
fn enter(rig: &mut Rig) {
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().is_fullscreen(), "the Viewer's button enters full screen");
    on_picture(rig);
}

/// Moves the pointer onto the picture, off its middle, and draws the frame that sees it.
fn on_picture(rig: &mut Rig) {
    let at = rig.places().picture.center() - vec2(240.0, 120.0);
    rig.harness.hover_at(at);
    rig.harness.step();
}

fn button(rig: &Rig, name: &str) -> Rect {
    rig.harness.get_by_role_and_label(Role::Button, name).rect()
}

fn has_button(rig: &Rig, name: &str) -> bool {
    rig.harness.query_by_role_and_label(Role::Button, name).is_some()
}

/// Clicks the button `name` and draws the frames that show what it opened (`full::open`).
fn open(rig: &mut Rig, name: &str) {
    rig.harness.get_by_role_and_label(Role::Button, name).click();
    rig.harness.run_steps(2);
}

/// Saves the shot `name`, if shots are on, and hands it back for the caller's pixel checks.
fn save(rig: &mut Rig, name: &str) -> Option<image::RgbaImage> {
    let path = shots::save(&mut rig.harness, name).unwrap()?;
    println!("shot {}", path.display());
    Some(image::open(&path).unwrap().to_rgba8())
}

/// Plays and rests the pointer until the chrome has faded away.
fn rest(rig: &mut Rig) {
    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing);
    on_picture(rig);
    rig.harness.run_steps(14);
    assert!(!has_button(rig, "More") && !has_button(rig, "Moments"), "at rest the chrome is away");
}

#[test]
fn the_full_screen_boards_of_the_viewer() {
    let _watchdog = Watchdog::new("full screen boards", DEADLINE);
    let (mut rig, _cold) = full_board("shot-full", None, SCREEN);
    // The title row's last button at the row's right edge, 4 into its 48 (`.title` 24 from the
    // top, 32 from the side); the dock's Moments one 40 button and its 8 gap from the right.
    let more = button(&rig, "More");
    assert!((more.right() - 1888.0).abs() <= 0.5 && (more.top() - 28.0).abs() <= 0.5, "{more:?}");
    let moments = button(&rig, "Moments");
    assert!((moments.right() - 1840.0).abs() <= 0.5, "Moments: {moments:?}");
    save(&mut rig, "full-chrome");

    rig.harness.hover_at(rig.strip_at(0.58));
    rig.harness.run_steps(4);
    save(&mut rig, "full-strip-hover");

    open(&mut rig, "Moments");
    assert!(has_button(&rig, "Jump to the headshot at 0:17"), "the Moments popup");
    save(&mut rig, "full-moments");
    rig.press(Key::Escape);
    assert!(rig.shell().editor().is_fullscreen(), "Escape closes the popup first");

    open(&mut rig, "Sound");
    let hint = rig.harness.query_by_role_and_label(Role::Label, "What you hear, not the file");
    assert!(hint.is_some(), "the Sound popup");
    save(&mut rig, "full-sound");
    rig.press(Key::Escape);

    rig.harness.hover_at(button(&rig, "Next clip").center());
    rig.harness.run_steps(4);
    save(&mut rig, "full-next-preview");

    on_picture(&mut rig);
    rig.harness.event(egui::Event::Text("?".to_owned()));
    rig.harness.run_steps(3);
    assert!(has_button(&rig, "Close"), "the keys sheet");
    save(&mut rig, "full-keys");
    rig.press(Key::Escape);

    rest(&mut rig);
    save(&mut rig, "full-rest");

    rig.press(Key::Space);
    rig.press(Key::Delete);
    rig.harness.run_steps(2);
    let body = "The clip is deleted permanently. This can't be undone.";
    assert!(rig.harness.query_by_label(body).is_some(), "Delete asks first");
    save(&mut rig, "full-delete");
}

#[test]
#[ignore = "shots: only writes its shot with BSP_SHOTS set; run with --ignored"]
fn the_full_screen_trim_board() {
    let _watchdog = Watchdog::new("full screen trim board", DEADLINE);
    let kept = Trim { start: TimeSpan::from_millis(12_400), end: frames(1232) };
    let (mut rig, _cold) = full_board("shot-full-trim", Some(kept), SCREEN);
    rig.press(Key::E);
    on_picture(&mut rig);
    assert_eq!(rig.shell().editor().mode(), Mode::Trim, "E opens Trim in full screen");
    assert!(rig.shell().editor().is_fullscreen(), "Trim stays in full screen");
    assert!(has_button(&rig, "Save as new clip"), "the trim bar");
    save(&mut rig, "full-trim");
}

#[test]
fn the_full_screen_end_card_board() {
    let _watchdog = Watchdog::new("full screen end board", DEADLINE);
    let (mut rig, _cold) = boards::board_at(
        "shot-full-end",
        (Mode::Viewer, None),
        fixture::BOARD_KINDS,
        (SCREEN, 0.0),
    );
    rig.click_at(rig.strip_at(0.995));
    rig.settle("the playhead near the end and both neighbours' first frames", |shell| {
        let editor = shell.editor();
        editor.player().shown().is_some_and(|shown| shown.index + 30 >= LAST)
            && editor.held_first_frames() == 2
    });
    enter(&mut rig);
    rig.press(Key::Space);
    rig.started();
    rig.clock.advance(TimeSpan::from_secs(2));
    rig.settle("the stop on the last frame", |shell| {
        let player = shell.editor().player();
        player.state() == PlayerState::Ready
            && player.position() >= frames(i64::try_from(LAST).unwrap())
    });
    rig.harness.step();
    assert!(has_button(&rig, "Replay") && has_button(&rig, "Play next"), "the end card");
    save(&mut rig, "full-end");
}

#[test]
#[ignore = "shots: only writes its shot with BSP_SHOTS set; run with --ignored"]
fn the_ambient_fill_beside_the_picture_on_a_wide_screen() {
    let _watchdog = Watchdog::new("full screen ambient board", DEADLINE);
    let (mut rig, _cold) = full_board("shot-full-ambient", None, WIDE);
    rest(&mut rig);
    let shot = save(&mut rig, "full-ambient").expect("the pixel checks need BSP_SHOTS");
    // The 16:9 picture fits 1920 wide in the middle of the screen; the 320 beside it at each side
    // hold the ambient fill, not black.
    for (x, y) in [(160, 300), (2400, 300), (160, 780), (2400, 780)] {
        let [red, green, blue, _] = shot.get_pixel(x, y).0;
        assert!(
            red.max(green).max(blue) > 12,
            "the ambient fill at {x}, {y}: {red} {green} {blue}"
        );
    }
}
