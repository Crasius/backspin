//! A kill's count is no moment of its own (`ui_editor::logic::moments`, Listed). Regression: the
//! Moments list read "0:29 Headshot, 0:29 6K, 0:31 Headshot, 0:31 7K, 0:37 Headshot, 0:37 8K, 0:42
//! Headshot, 0:42 9K", and the strip's plates carried the counts.
//!
//! On that clip ([`fixture::streak_clip`]) the Viewer's list, the strip's plates, J and L, and in
//! full screen the Moments popup, its count and the moment pill hold one moment per kill, and the
//! clip's sidecar stays as it was. With `BSP_SHOTS` set, the list and the strip are shot too.

use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Color32, Key, Shape};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{Labels, Mode};
use ui_theme::test_support::shots;

use crate::DEADLINE;
use crate::fixture;
use crate::rig::{BOARD, Rig, Setup};
use crate::shots as boards;

/// A plate's fill on the strip (`filmstrip::plates`: black at 70 %).
const PLATE_FILL: Color32 = Color32::from_black_alpha(179);
/// The caption strip's room above the stage in the shots.
const CAPTION: f32 = 32.0;
/// The streak clip's moments: its four headshots.
const HEADSHOTS: [&str; 4] = [
    "Jump to the headshot at 0:29",
    "Jump to the headshot at 0:31",
    "Jump to the headshot at 0:37",
    "Jump to the headshot at 0:42",
];
/// The frames J and L land on: two seconds before each headshot, at the clip's 30 fps.
const LANDINGS: [usize; 4] = [810, 870, 1050, 1200];

/// The plates the last frame painted: the round ones (one marker) and the wider ones (more than
/// one marker).
pub(crate) fn plates(rig: &Rig) -> (usize, usize) {
    let shapes = &rig.harness.output().shapes;
    let count = |is_plate: fn(&Shape) -> bool| {
        shapes.iter().filter(|clipped| is_plate(&clipped.shape)).count()
    };
    (
        count(|shape| matches!(shape, Shape::Circle(circle) if circle.fill == PLATE_FILL)),
        count(|shape| matches!(shape, Shape::Rect(rect) if rect.fill == PLATE_FILL)),
    )
}

/// The moments' rows on screen, top to bottom, by what a click on each does.
fn rows(rig: &Rig) -> Vec<String> {
    rig.harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|name| name.starts_with("Jump to the "))
        .collect()
}

fn frame_shown(rig: &Rig) -> Option<usize> {
    rig.shell().editor().player().shown().map(|shown| shown.index)
}

#[test]
fn a_kills_count_is_no_moment_in_the_list_on_the_strip_or_for_j_and_l() {
    let _watchdog = Watchdog::new("moments streak", DEADLINE);
    let mut rig = Rig::new("moments-streak", BOARD, Setup::labels(Labels::Off));
    let entry = fixture::streak_clip(rig.dir.path(), 41);
    let stored = std::fs::read(&entry.sidecar_path).unwrap();
    assert_eq!(entry.sidecar.markers.len(), 8, "the clip holds each kill and its count");
    rig.open_entry(entry.clone());

    assert_eq!(rows(&rig), HEADSHOTS, "the Viewer's list: one row per kill");
    assert_eq!(plates(&rig), (3, 1), "the strip: one plate per kill, the run's name on its last");

    for landing in LANDINGS {
        rig.press(Key::L);
        rig.settle_on(landing);
    }
    rig.press(Key::L);
    rig.harness.run_steps(2);
    assert_eq!(frame_shown(&rig), Some(LANDINGS[3]), "L after the last moment stays");
    rig.press(Key::J);
    rig.settle_on(LANDINGS[2]);

    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().is_fullscreen());
    assert_eq!(plates(&rig), (3, 1), "the same plates in full screen");
    rig.harness.get_by_role_and_label(Role::Button, "Moments").click();
    rig.harness.run_steps(2);
    assert_eq!(rows(&rig), HEADSHOTS, "the Moments popup: one row per kill");
    let count = rig.harness.query_by_role_and_label(Role::Label, "4");
    assert!(count.is_some(), "the popup's head counts the four kills");
    rig.press(Key::Escape);
    rig.harness.step();
    assert!(rows(&rig).is_empty(), "Escape closed the popup");
    rig.press(Key::L);
    let pill = rig.harness.query_by_label_contains("Moment 4 of 4");
    assert!(pill.is_some(), "L from the third kill's landing: the fourth of four moments");
    rig.settle_on(LANDINGS[3]);

    let kept = std::fs::read(&entry.sidecar_path).unwrap();
    assert_eq!(kept, stored, "the sidecar on disk is the one written before the clip opened");
    assert!(String::from_utf8_lossy(&kept).contains("multi_kill"), "the counts stay stored");
    assert!(rig.last_update().is_none(), "and the stage wrote no update of the clip");
}

/// The Viewer's list and strip on that clip, and the Moments popup in full screen: the shots
/// `Moments-viewer` and `Moments-full`.
#[test]
fn the_owners_streak_in_the_viewer_and_the_full_screen_popup() {
    let _watchdog = Watchdog::new("moments streak shots", DEADLINE);
    let entry = |dir: &std::path::Path| fixture::streak_clip(dir, 41);
    let (mut rig, _cold) =
        boards::board_with("shot-moments", Mode::Viewer, (&entry, None), (BOARD, CAPTION));
    rig.click_at(rig.strip_at(35.0 / 56.0));
    rig.settle_on(1050);
    rig.harness.remove_cursor();
    rig.harness.run_steps(2);
    // Both saved before the checks, so a failing one still leaves the pictures to compare.
    save(&mut rig, "Moments-viewer");
    let listed = rows(&rig).len();

    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(2);
    rig.harness.get_by_role_and_label(Role::Button, "Moments").click();
    rig.harness.run_steps(2);
    save(&mut rig, "Moments-full");
    assert_eq!(listed, HEADSHOTS.len(), "one row per kill in the Viewer's list");
    assert_eq!(rows(&rig).len(), HEADSHOTS.len(), "one row per kill in the popup");
}

/// Saves the shot `name`, if shots are on.
fn save(rig: &mut Rig, name: &str) {
    if let Some(path) = shots::save(&mut rig.harness, name).unwrap() {
        println!("shot {}", path.display());
    }
}
