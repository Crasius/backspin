//! The filmstrip of both pages: a click seeks and a drag scrubs, the preview popup once the
//! pointer rests with the time and the moment, Trim's handles with their popup while the picture
//! stays, Escape giving a drag up, "Snap to moments", the page's keys while the strip has the
//! focus, and the strip key.

use bsp_media::test_support::{TempDir, frames};
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_store::library::{self, ClipEntry};
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Key, Pos2, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::strips::StripKey;
use ui_editor::{FeedKill, Labels, Mode};
use ui_player::PlayerState;
use ui_theme::theme::tokens;
use ui_widgets::controls::filmstrip::feed::{Fighter, Kill};

use crate::DEADLINE;
use crate::fixture::{self, clip_entry};
use crate::rig::{BOARD, Rig, Setup};

/// The popup's words as a screen reader reads them, if it shows.
fn popup(rig: &Rig) -> Option<String> {
    let mut tooltips = rig.harness.query_all_by_role(Role::Tooltip);
    tooltips.find_map(|node| node.accesskit_node().label())
}

/// Presses at `from`, moves to `to` in four steps and lets go there.
fn drag(rig: &mut Rig, from: Pos2, to: Pos2) {
    press_and_move(rig, from, to);
    rig.harness.drop_at(to);
    rig.harness.run_steps(2);
}

/// Presses at `from` and moves to `to` in four steps, holding the button, then holds still for a
/// frame: the stage draws a move in the frame after it.
fn press_and_move(rig: &mut Rig, from: Pos2, to: Pos2) {
    rig.harness.hover_at(from);
    rig.harness.step();
    rig.harness.drag_at(from);
    rig.harness.step();
    for step in 1..=4_u8 {
        rig.harness.hover_at(from + (to - from) * (f32::from(step) / 4.0));
        rig.harness.step();
    }
    rig.harness.step();
}

/// Where the start handle stands: left of the kept part's start at `fraction`.
fn start_handle(rig: &Rig, fraction: f32) -> Pos2 {
    rig.strip_at(fraction) - vec2(tokens::HANDLE_WIDTH / 2.0, 0.0)
}

#[test]
fn the_viewer_trims_both_ends_in_place_and_escape_discards_the_edit() {
    let _watchdog = Watchdog::new("viewer handles", DEADLINE);
    let mut rig = Rig::open("viewer-handles", Labels::Off);
    let places = rig.places();
    let actions =
        |rig: &Rig| rig.harness.query_by_role_and_label(Role::Button, "Save as new clip").is_some();
    assert!(!actions(&rig));
    let offset = vec2(6.0, 0.0);
    let from = start_handle(&rig, 0.0) - offset;
    let to = start_handle(&rig, 0.2) - offset;
    drag(&mut rig, from, to);
    assert_eq!(rig.shell().editor().trim(), Some((frames(18), frames(89))));
    assert!(actions(&rig));
    assert_eq!(rig.places().strip, places.strip);
    assert_eq!(rig.places().picture, places.picture);
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);
    let from = rig.strip_at(1.0) + offset;
    let to = rig.strip_at(0.8) + offset;
    press_and_move(&mut rig, from, to);
    assert_eq!(rig.shell().editor().trim(), Some((frames(18), frames(71))));
    rig.press(Key::Escape);
    rig.harness.drop_at(to);
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().trim(), Some((frames(18), frames(89))));
    drag(&mut rig, from, to);
    assert_eq!(rig.shell().editor().trim(), Some((frames(18), frames(71))));
    rig.press(Key::Escape);
    rig.harness.run_steps(2);
    assert!(!actions(&rig));
    assert_eq!(rig.shell().editor().trim(), Some((frames(0), frames(89))));
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);
}

#[test]
fn a_click_on_the_strip_seeks_to_the_frame_under_it_and_a_drag_scrubs() {
    let _watchdog = Watchdog::new("strip seek", DEADLINE);
    let mut rig = Rig::open("strip-seek", Labels::Off);
    // Halfway into a frame: the strip shows the frame on screen at a time, a point on a frame's
    // first moment could read as the frame before.
    let frame = |index: f32| rig.strip_at((index + 0.5) / 90.0);
    let (seek, from, to) = (frame(45.0), frame(18.0), frame(72.0));
    rig.click_at(seek);
    rig.settle_on(45);
    assert_progress(&rig, 0.0, 0.5);
    drag(&mut rig, from, to);
    rig.settle_on(72);
    assert_eq!(rig.shell().editor().player().position(), frames(72), "the frame at 2.4 s");
    assert_progress(&rig, 0.0, 0.8);
    rig.click_at(seek);
    rig.settle_on(45);
    rig.press(Key::I);
    rig.settle_on_label("Save as new clip");
    rig.click_at(to);
    rig.settle_on(72);
    assert_progress(&rig, 0.5, 0.8);
}

/// The played frames and the vertical marker meet at the displayed frame, even when the
/// pointer is elsewhere. The seek target ends with the handles.
#[track_caller]
fn assert_progress(rig: &Rig, start: f32, position: f32) {
    let strip = rig.places().strip;
    let slider = rig.harness.get_by_role_and_label(Role::Slider, "Position in the clip");
    assert!(slider.rect().bottom() <= strip.bottom() + tokens::PLAYHEAD_OVERHANG);
    let left = rig.strip_at(start).x;
    let x = rig.strip_at(position).x;
    let near = |a: f32, b: f32| (a - b).abs() < 0.1;
    let shapes = &rig.harness.output().shapes;
    let has_tint = shapes.iter().any(|s| {
        matches!(&s.shape, egui::Shape::Rect(r) if r.rect.y_range() == strip.y_range()
            && near(r.rect.left(), left) && near(r.rect.right(), x)
            && r.fill.b() > r.fill.r() && r.fill.a() < 255)
    });
    let has_marker = shapes.iter().any(|s| {
        matches!(&s.shape, egui::Shape::Rect(r) if near(r.rect.center().x, x)
            && r.rect.top() < strip.top() && r.rect.bottom() > strip.bottom()
            && r.rect.width() <= tokens::PLAYHEAD_WIDTH && r.stroke.width > 0.0)
    });
    let has_rail = shapes.iter().any(|s| {
        matches!(&s.shape, egui::Shape::LineSegment { points, .. }
            if points[0].y > strip.bottom() && near(points[0].x, strip.left())
                && near(points[1].x, strip.right()))
    });
    assert!(
        has_tint && has_marker && !has_rail,
        "at {position} tint={has_tint} marker={has_marker} rail={has_rail}"
    );
}

#[test]
fn the_popup_shows_once_the_pointer_rests_with_the_time_and_the_moment() {
    let _watchdog = Watchdog::new("strip popup", DEADLINE);
    let mut rig = Rig::open("strip-popup", Labels::Off);
    rig.harness.hover_at(rig.strip_at(1.0 / 3.0));
    rig.harness.step();
    assert_eq!(popup(&rig), None, "a pointer that just came shows nothing");
    // The dwell, then the popup's first frame, which egui lays out unseen.
    rig.harness.run_steps(3);
    assert_eq!(popup(&rig).as_deref(), Some("0:01, Kill"), "rested on the kill");
    rig.harness.hover_at(rig.strip_at(0.75));
    rig.harness.run_steps(3);
    assert_eq!(popup(&rig).as_deref(), Some("0:02"), "no moment near: the time alone");
    rig.harness.remove_cursor();
    rig.harness.step();
    assert_eq!(popup(&rig), None, "gone with the pointer");
}

/// Four kills in a row, all told: the run's plate lists them, a kill before it only its own.
#[test]
fn a_runs_plate_shows_everyone_it_killed() {
    let _watchdog = Watchdog::new("strip feed", DEADLINE);
    let mut rig = Rig::new("strip-feed", BOARD, Setup::labels(Labels::Off));
    let entry = fixture::streak_clip(rig.dir.path(), 41);
    let kills: Vec<_> =
        entry.sidecar.markers.iter().filter(|marker| marker.kind == "headshot").collect();
    let someone = |name: &str| Fighter { picture: None, name: name.to_owned() };
    let mut told: Vec<FeedKill> = kills
        .iter()
        .zip([(1, "Ashe"), (2, "Jinx"), (3, "Lux"), (4, "Teemo")])
        .map(|(marker, (run, victim))| FeedKill {
            kind: marker.kind.clone(),
            at: marker.at,
            run,
            kill: Kill {
                killer: Some(someone("Twitch")),
                victim: someone(victim),
                assists: vec![someone("Sona")],
            },
        })
        .collect();
    let length = entry.sidecar.duration.as_secs_f64();
    #[expect(clippy::cast_possible_truncation, reason = "a fraction of the strip")]
    let at = |place: usize| (kills[place].at.as_secs_f64() / length) as f32;
    let (first, last) = (at(0), at(3));
    rig.open_entry(entry.clone());
    assert!(rig.editor().wants_feed(1));
    rig.editor().set_feed(1, told.clone());
    assert!(!rig.editor().wants_feed(1));

    let plate = |rig: &Rig, at| pos2(rig.strip_at(at).x, rig.places().strip.top() + 2.0);
    // On the words of the plate, away from the kill's own line.
    let over_run = plate(&rig, last) + vec2(12.0, 0.0);
    rig.harness.hover_at(over_run);
    rig.harness.run_steps(4);
    let four = "0:42, Headshot: Twitch killed Ashe, Twitch killed Jinx, Twitch killed Lux, \
                Twitch killed Teemo";
    assert_eq!(popup(&rig).as_deref(), Some(four));
    rig.harness.hover_at(plate(&rig, first));
    rig.harness.run_steps(4);
    assert_eq!(popup(&rig).as_deref(), Some("0:29, Headshot: Twitch killed Ashe"));

    told.remove(1);
    rig.editor().set_feed(2, told);
    rig.harness.hover_at(over_run);
    rig.harness.run_steps(4);
    assert_eq!(popup(&rig).as_deref(), Some("0:42, Headshot"), "three kills are no four");
}

#[test]
fn a_handle_drag_moves_its_point_with_its_popup_and_escape_gives_it_up() {
    let _watchdog = Watchdog::new("strip handle", DEADLINE);
    let mut rig = Rig::trim("strip-handle", Labels::Off);
    rig.click_at(rig.strip_at(0.5));
    rig.settle_on(45);
    rig.harness.remove_cursor();
    rig.harness.step();
    // A quarter frame past 1 s: the kill's frame.
    let to = rig.strip_at((1.0 + 1.0 / 120.0) / 3.0);
    let handle = start_handle(&rig, 0.0);
    press_and_move(&mut rig, handle, to);
    assert_eq!(popup(&rig).as_deref(), Some("Start 0:01.00, Kill"), "over the handle");
    let editor = rig.shell().editor();
    assert_eq!(editor.trim(), Some((frames(30), frames(89))), "the start follows the handle");
    assert_eq!(editor.player().position(), frames(45), "the picture stays");
    rig.press(Key::Escape);
    assert_eq!(rig.shell().editor().trim(), Some((frames(0), frames(89))), "given up");
    assert_eq!(rig.shell().editor().mode(), Mode::Trim, "and only the drag");
    rig.harness.drop_at(to);
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().trim(), Some((frames(0), frames(89))));

    drag(&mut rig, handle, to);
    assert_eq!(rig.shell().editor().trim(), Some((frames(30), frames(89))), "dropped");
    assert!(rig.shell().editor().has_unsaved());
}

#[test]
fn a_handle_near_a_moment_snaps_to_it_unless_snap_is_off() {
    let _watchdog = Watchdog::new("strip snap", DEADLINE);
    let mut rig = Rig::new("strip-snap", BOARD, Setup::labels(Labels::Off));
    rig.editor().enter(Mode::Trim);
    let entry = fixture::board_clip(rig.dir.path(), 21, None);
    rig.open_entry(entry);
    // 5 points right of the kill at 12.4 s: about 0.2 s of the 56 s clip on the 1378 point strip.
    let kill = 12.4 / 56.0;
    let near = rig.strip_at(kill) + vec2(5.0, 0.0);
    let handle = start_handle(&rig, 0.0);
    drag(&mut rig, handle, near);
    let start = rig.shell().editor().trim().unwrap().0;
    assert_eq!(start, TimeSpan::from_millis(12_400), "on the kill");

    rig.harness.get_by_role_and_label(Role::Switch, "Snap to moments").click();
    rig.harness.step();
    assert!(!rig.shell().editor().playback().snap, "kept with the playback state");
    let handle = start_handle(&rig, kill);
    drag(&mut rig, handle, near);
    let start = rig.shell().editor().trim().unwrap().0;
    assert_eq!(start, frames(378), "where it was dropped: {start:?}");
}

#[test]
fn the_focused_strip_leaves_the_pages_keys_working() {
    let _watchdog = Watchdog::new("strip focus", DEADLINE);
    let mut rig = Rig::new("strip-focus", BOARD, Setup::labels(Labels::Off));
    let entry = fixture::board_clip(rig.dir.path(), 21, None);
    rig.open_entry(entry);
    rig.harness.get_by_role_and_label(Role::Slider, "Position in the clip").focus();
    rig.harness.step();
    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Playing, "Space plays");
    rig.press(Key::L);
    let position = rig.shell().editor().player().position();
    assert_eq!(position, frames(312), "L goes to the kill at 12.4 s, two seconds before it");
}

/// US-09: a rename keeps the strip; a rewritten file, another clip or another height makes a
/// new one.
#[test]
fn the_strip_key_names_the_clips_own_content() {
    let dir = TempDir::new("strip-key");
    let entry = clip_entry(dir.path(), "first", 7);
    let key = StripKey::of(&entry, 144);
    assert!(key.cold_key().starts_with("strip/v1/"), "{}", key.cold_key());
    assert_eq!(key.cells, 16, "sixteen frames");
    let renamed = library::rename(&entry, "Ace on Mirage").unwrap();
    assert_ne!(renamed.video_path, entry.video_path);
    assert_eq!(StripKey::of(&renamed, 144), key, "a rename keeps the strip");
    let rewritten =
        ClipEntry { size: ByteSize::from_bytes(entry.size.as_bytes() + 1), ..entry.clone() };
    assert_ne!(StripKey::of(&rewritten, 144), key);
    let other = clip_entry(dir.path(), "second", 8);
    assert_ne!(StripKey::of(&other, 144), key);
    assert_ne!(StripKey::of(&entry, 216), key);
}
