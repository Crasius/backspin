//! Trim on the fixture clips: I and O on exact frames; "Trim this clip" asking once and then
//! cutting the clip's own file, its sidecar and picture; a cut that fails leaving the clip as it
//! was; "Save as new clip" (and Enter) writing the kept part losslessly with the kept tracks;
//! Cancel, the steppers, Loop, Enter on a focused button; points left unsaved kept with the stage
//! on leaving (UW-07); and a trim an older version kept in the sidecar.

use bsp_media::test_support::frames;
use bsp_model::clip::{AudioTrackKind, ClipKind, Label, Trim};
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use bsp_testkit::Watchdog;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use ui_editor::{EditorAction, Labels, Mode};
use ui_player::PlayerState;

use crate::rig::{BOARD, Rig, Setup};
use crate::{DEADLINE, fixture};

/// The question's heading for the fixture clip, and its line without and with a track off.
const QUESTION: &str = "Trim \u{201c}Mirage\u{201d}?";
const NO_WAY_BACK: &str =
    "Everything outside the kept part is removed from its file. This cannot be undone.";
const NO_WAY_BACK_SOUND: &str = "Everything outside the kept part and the sound tracks switched \
                                 off are removed from its file. This cannot be undone.";

/// Steps to frame `start`, sets the start there, steps a second on and sets the end: frames
/// `start` to `start + 30`.
fn keep_a_second(rig: &mut Rig, start: usize) {
    for _ in 0..start {
        rig.press(Key::Period);
    }
    rig.settle_on(start);
    rig.press(Key::I);
    rig.press_with(Modifiers::SHIFT, Key::ArrowRight);
    rig.settle_on(start + 30);
    rig.press(Key::O);
}

/// Clicks the `role` named `name`, draws the frame that takes the click and the one that shows
/// what it did (a question opens on the frame after its button's).
fn click(rig: &mut Rig, role: Role, name: &str) {
    rig.harness.get_by_role_and_label(role, name).click();
    rig.harness.run_steps(3);
}

fn is_asking(rig: &Rig) -> bool {
    rig.harness.query_by_label(QUESTION).is_some()
}

/// The names in the clip's folder, sorted.
fn names(rig: &Rig) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(rig.dir.path())
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn trim_this_clip_asks_once_and_cuts_the_clips_own_file() {
    let _watchdog = Watchdog::new("trim cut", DEADLINE);
    let mut rig = Rig::trim("trim-cut", Labels::Record);
    assert_eq!(rig.shell().editor().frame_count(), Some(90));
    keep_a_second(&mut rig, 10);
    assert_eq!(rig.shell().editor().trim(), Some((frames(10), frames(40))), "exact frames");
    assert!(rig.shell().editor().has_unsaved());
    let before = bsp_store::library::read_entry(rig.clip_path()).unwrap();

    // The question, and the two ways out of it that change nothing.
    click(&mut rig, Role::Button, "Trim this clip");
    assert!(is_asking(&rig), "it asks first");
    assert!(rig.harness.query_by_label(NO_WAY_BACK).is_some(), "and says there is no way back");
    rig.press(Key::Escape);
    rig.harness.step();
    assert!(!is_asking(&rig), "Escape closes the question");
    assert_eq!(rig.shell().editor().mode(), Mode::Trim, "and only the question");
    click(&mut rig, Role::Button, "Trim this clip");
    let cancel = rig.harness.get_all_by_role_and_label(Role::Button, "Cancel");
    let controls = rig.places().controls;
    let in_question = cancel.into_iter().find(|button| !controls.contains_rect(button.rect()));
    in_question.expect("the question's Cancel").click();
    rig.harness.run_steps(3);
    assert!(!is_asking(&rig), "Cancel closes the question");
    assert_eq!(rig.shell().editor().trim(), Some((frames(10), frames(40))), "the points stay");
    assert!(rig.last_update().is_none(), "nothing written");
    assert_eq!(bsp_media::probe(rig.clip_path()).unwrap().frames, 90, "the file is whole");

    // Yes, with the microphone switched off: the question names the tracks too.
    click(&mut rig, Role::Switch, "Keep Microphone");
    click(&mut rig, Role::Button, "Trim this clip");
    assert!(rig.harness.query_by_label(NO_WAY_BACK_SOUND).is_some(), "the tracks go too");
    click(&mut rig, Role::Button, "Trim clip");
    rig.settle("the cut clip open again", |shell| {
        let editor = shell.editor();
        editor.frame_count() == Some(31) && editor.player().shown().is_some()
    });
    let editor = rig.shell().editor();
    assert_eq!(editor.mode(), Mode::Viewer, "back in the Viewer");
    assert_eq!(editor.trim(), Some((frames(0), frames(30))), "the whole cut clip");
    assert!(!editor.has_unsaved());
    assert!(rig.harness.query_by_label_contains("Trimmed").is_some(), "the toast says so");

    // The file is the kept part, under the clip's own name.
    let probe = bsp_media::probe(rig.clip_path()).unwrap();
    assert_eq!(probe.frames, 31, "frames 10 to 40");
    let tracks: Vec<_> = probe.audio.iter().map(|track| track.kind).collect();
    assert_eq!(tracks, [AudioTrackKind::Game], "the microphone was not kept");
    let stem = rig.clip_path().file_stem().unwrap().to_string_lossy().into_owned();
    let pair = [format!("{stem}.jpg"), format!("{stem}.json"), format!("{stem}.mp4")];
    assert_eq!(names(&rig), pair, "the pair and its picture, no temp file");

    // The sidecar is the clip's own, on the new file.
    let after = bsp_store::library::read_entry(rig.clip_path()).unwrap();
    assert_eq!(rig.last_update(), Some(after.clone()), "the library is told");
    let sidecar = &after.sidecar;
    assert_eq!((sidecar.id, sidecar.kind), (before.sidecar.id, before.sidecar.kind));
    assert_eq!((sidecar.created, &sidecar.title), (before.sidecar.created, &before.sidecar.title));
    assert_eq!(sidecar.duration, probe.duration, "the written file's length");
    assert_eq!(sidecar.trim, None);
    let moments: Vec<_> = sidecar.markers.iter().map(|marker| marker.at).collect();
    assert_eq!(moments, [frames(30) - frames(10)], "the kill moved; the assist is out");
    assert_eq!(sidecar.audio.len(), 1);
    assert_eq!(sidecar.labels, [Label::Kept], "the auto clip earns its verdict (DT-10)");
    let stamp = bsp_store::library::picture::Stamp::of(&after);
    let picture = bsp_store::library::picture::read_stored(&after.video_path, stamp);
    assert!(picture.is_some(), "its picture was made again, with the new file's stamp");
}

/// Sets or clears the read-only attribute of `path`.
fn set_read_only(path: &std::path::Path, is_read_only: bool) {
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(is_read_only);
    std::fs::set_permissions(path, permissions).unwrap();
}

/// The cut fails at its last step, after the new video took the clip's name: the sidecar cannot
/// be written, and the old video goes back.
#[test]
fn a_cut_that_fails_leaves_the_clip_as_it_was() {
    let _watchdog = Watchdog::new("trim cut fails", DEADLINE);
    let mut rig = Rig::trim("trim-fails", Labels::Off);
    keep_a_second(&mut rig, 10);
    let before = bsp_store::library::read_entry(rig.clip_path()).unwrap();
    let (video, sidecar) = (std::fs::read(rig.clip_path()), std::fs::read(&before.sidecar_path));
    let folder = names(&rig);
    set_read_only(&before.sidecar_path, true);

    click(&mut rig, Role::Button, "Trim this clip");
    click(&mut rig, Role::Button, "Trim clip");
    rig.settle("the reason", |shell| !shell.toasts.is_empty() && !shell.editor().is_busy());
    set_read_only(&before.sidecar_path, false);
    rig.harness.run_steps(2);
    let reason = "it is as it was. Windows did not let Backspin change the clip's files.";
    assert!(rig.harness.query_by_label_contains(reason).is_some(), "the toast says why");
    assert_eq!(std::fs::read(rig.clip_path()).ok(), video.ok(), "the video, byte for byte");
    assert_eq!(std::fs::read(&before.sidecar_path).ok(), sidecar.ok(), "the sidecar too");
    assert_eq!(names(&rig), folder, "no temp file stays");
    assert!(rig.last_update().is_none(), "the library hears nothing");

    // The clip plays again, in Trim, with the user's points: the next try needs no new work.
    rig.settle("the clip open again", |shell| shell.editor().player().shown().is_some());
    let editor = rig.shell().editor();
    assert_eq!(editor.mode(), Mode::Trim);
    assert_eq!(editor.trim(), Some((frames(10), frames(40))), "the points stay");
    click(&mut rig, Role::Button, "Trim this clip");
    click(&mut rig, Role::Button, "Trim clip");
    rig.settle("the cut", |shell| shell.editor().frame_count() == Some(31));
    assert_eq!(bsp_media::probe(rig.clip_path()).unwrap().frames, 31, "with the sidecar free");
}

#[test]
fn the_viewer_saves_the_selection_as_a_copy_and_keeps_the_source() {
    let _watchdog = Watchdog::new("viewer copy", DEADLINE);
    let mut rig = Rig::open("viewer-copy", Labels::Record);
    let original = std::fs::read(rig.clip_path()).unwrap();
    rig.press(Key::Period);
    rig.settle_on(1);
    rig.press(Key::I);
    rig.click_at(rig.strip_at(31.5 / 90.0));
    rig.settle_on(31);
    rig.press(Key::O);
    rig.press(Key::Enter);
    rig.settle("the saved copy", |shell| shell.library.len() == 2);
    let saved = &rig.shell().library[1];
    assert_eq!(bsp_media::probe(&saved.video_path).unwrap().frames, 31);
    assert_eq!(std::fs::read(rig.clip_path()).unwrap(), original);
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer);
}

#[test]
fn save_as_new_clip_writes_the_kept_part_losslessly_with_the_kept_tracks() {
    let _watchdog = Watchdog::new("trim new clip", DEADLINE);
    let mut rig = Rig::trim("trim-new", Labels::Record);
    keep_a_second(&mut rig, 10);
    click(&mut rig, Role::Switch, "Keep Microphone");
    click(&mut rig, Role::Button, "Save as new clip");
    rig.settle("the new clip in the library", |shell| shell.library.len() == 2);
    let saved = rig.shell().library[1].clone();
    assert_eq!(
        (saved.sidecar.kind, saved.sidecar.source_clip),
        (ClipKind::Export, Some(rig.entry.id))
    );
    assert_eq!(saved.video_path.parent(), rig.clip_path().parent(), "beside the source");
    let probe = bsp_media::probe(&saved.video_path).unwrap();
    assert_eq!(probe.frames, 31, "frames 10 to 40, copied");
    let tracks: Vec<_> = probe.audio.iter().map(|track| track.kind).collect();
    assert_eq!(tracks, [AudioTrackKind::Game], "the microphone was not kept");
    let stamp = bsp_store::library::picture::Stamp::of(&saved);
    let picture = bsp_store::library::picture::read_stored(&saved.video_path, stamp);
    assert!(picture.is_some(), "the new clip has its picture beside it, with its stamp");
    let moments: Vec<_> = saved.sidecar.markers.iter().map(|marker| marker.at).collect();
    assert_eq!(
        moments,
        [frames(30) - frames(10)],
        "the kill moved to its offset; the assist is out"
    );
    assert_eq!(rig.shell().editor().mode(), Mode::Trim, "Trim stays");
    assert_eq!(bsp_media::probe(rig.clip_path()).unwrap().frames, 90, "the source stays whole");
    assert_eq!(rig.shell().editor().trim(), Some((frames(10), frames(40))), "with its points");

    // The toast stands in the picture's room, never over the panels (UL-14).
    rig.settle("the saved toast", |shell| shell.toast_rect.is_positive());
    let (places, toast) = (rig.places(), rig.shell().toast_rect);
    for part in [places.head, places.aside, places.bottom] {
        assert!(!toast.intersects(part), "{toast:?} over {part:?}");
    }
    // The source earns its verdict (DT-10, opted in), and nothing else in its sidecar changes.
    rig.settle("the source's label", |shell| {
        shell.actions.iter().any(|action| {
            matches!(action, EditorAction::Updated(entry) if entry.sidecar.labels.contains(&Label::Kept))
        })
    });
    let source = bsp_store::library::read_entry(rig.clip_path()).unwrap();
    assert_eq!(source.sidecar.trim, None, "no trim goes into a sidecar");
}

/// Regression: the free-name check looked at the video only, so a sidecar left behind under the new
/// clip's name made the save fail after the trim (`write_new` never replaces a sidecar). Enter is
/// "Save as new clip".
#[test]
fn a_sidecar_left_under_the_new_clips_name_sends_the_save_to_the_next_name() {
    let _watchdog = Watchdog::new("leftover sidecar", DEADLINE);
    let mut rig = Rig::trim("leftover", Labels::Off);
    keep_a_second(&mut rig, 0);
    rig.press(Key::Enter);
    rig.settle("the first new clip", |shell| shell.library.len() == 2);
    let first = rig.shell().library[1].clone();
    // Its video gone, its sidecar left: the name looks free to a check of the video alone.
    std::fs::remove_file(&first.video_path).unwrap();
    let leftover = std::fs::read(&first.sidecar_path).unwrap();

    click(&mut rig, Role::Button, "Save as new clip");
    rig.settle("the second new clip", |shell| shell.library.len() == 3);
    let second = rig.shell().library[2].clone();
    let stem = |entry: &ClipEntry| entry.video_path.file_stem().unwrap().to_owned();
    let expected = format!("{} (2)", stem(&first).to_string_lossy());
    assert_eq!(stem(&second).to_string_lossy(), expected, "the next free name");
    assert_eq!(bsp_media::probe(&second.video_path).unwrap().frames, 31, "frames 0 to 30");
    assert_eq!(std::fs::read(&first.sidecar_path).unwrap(), leftover, "the leftover untouched");
}

#[test]
fn cancel_drops_the_points_and_goes_back() {
    let _watchdog = Watchdog::new("trim cancel", DEADLINE);
    let mut rig = Rig::trim("trim-cancel", Labels::Off);
    keep_a_second(&mut rig, 5);
    assert!(rig.shell().editor().has_unsaved());
    click(&mut rig, Role::Button, "Cancel");
    let editor = rig.shell().editor();
    assert_eq!(editor.mode(), Mode::Viewer, "back to the Viewer");
    assert_eq!(editor.trim(), Some((frames(0), frames(89))), "the whole clip");
    assert!(!editor.has_unsaved());
    rig.harness.run_steps(3);
    assert!(rig.last_update().is_none(), "nothing written");
}

#[test]
fn enter_on_a_focused_button_presses_it_and_saves_nothing() {
    let _watchdog = Watchdog::new("trim enter", DEADLINE);
    let mut rig = Rig::trim("trim-enter", Labels::Off);
    keep_a_second(&mut rig, 5);
    rig.harness.get_by_role_and_label(Role::Button, "Cancel").focus();
    rig.harness.step();
    rig.press(Key::Enter);
    rig.harness.step();
    let editor = rig.shell().editor();
    assert_eq!((editor.mode(), editor.has_unsaved()), (Mode::Viewer, false), "Cancel pressed");
    rig.harness.run_steps(3);
    assert!(!rig.shell().editor().is_busy() && rig.shell().library.len() == 1, "no save");
}

#[test]
fn points_left_unsaved_stay_with_the_stage_and_come_back() {
    let _watchdog = Watchdog::new("unsaved points", DEADLINE);
    let mut rig = Rig::trim("unsaved", Labels::Off);
    for _ in 0..5 {
        rig.press(Key::Period);
    }
    rig.settle_on(5);
    rig.press(Key::I);
    rig.press(Key::Escape);
    assert_eq!(rig.shell().editor().mode(), Mode::Viewer, "Escape goes back");
    assert!(rig.shell().editor().has_unsaved(), "the points stay");

    rig.editor().close();
    rig.harness.run_steps(3);
    assert!(!rig.shell().editor().is_busy() && rig.last_update().is_none(), "nothing is written");
    let on_disk = bsp_store::library::read_entry(rig.clip_path()).unwrap();
    assert_eq!(on_disk.sidecar.trim, None, "no trim goes into a sidecar");

    rig.open_entry(rig.entry.clone());
    assert_eq!(rig.shell().editor().trim(), Some((frames(5), frames(89))), "back on open");
    assert!(rig.shell().editor().has_unsaved(), "and still not saved");
    assert_eq!(rig.shell().editor().player().position(), frames(0), "the Viewer plays it whole");

    // Cancel drops them for good.
    rig.press(Key::E);
    click(&mut rig, Role::Button, "Cancel");
    rig.editor().close();
    rig.open_entry(rig.entry.clone());
    assert_eq!(rig.shell().editor().trim(), Some((frames(0), frames(89))), "the whole clip");
}

/// Old sidecars: a trim an older version kept in the sidecar still reads. The Viewer plays the
/// whole file, Trim opens with those points set and unsaved, and a cut clears it.
#[test]
fn a_trim_an_older_version_kept_in_the_sidecar_opens_as_unsaved_points() {
    let _watchdog = Watchdog::new("old sidecar trim", DEADLINE);
    let mut rig = Rig::new("old-trim", BOARD, Setup::labels(Labels::Off));
    let trim = Trim { start: frames(30), end: frames(60) };
    let entry = fixture::trimmed_entry(rig.dir.path(), "Trimmed", 11, trim);
    rig.open_entry(entry.clone());
    rig.settle_on(0);
    let editor = rig.shell().editor();
    assert_eq!(editor.player().position(), frames(0), "the Viewer opens on the first frame");
    assert_eq!(editor.trim(), Some((frames(30), frames(60))), "Trim holds the old points");
    assert!(editor.has_unsaved(), "as points no file holds yet");

    // The Viewer plays past the old end, to the file's last frame.
    rig.press(Key::Space);
    rig.started();
    rig.clock.advance(TimeSpan::from_secs(4));
    rig.settle("the stop on the last frame", |shell| {
        let player = shell.editor().player();
        player.state() == PlayerState::Ready && player.position() == frames(89)
    });

    // A direct cut starts from the visible whole clip. Recreating the old range is still an edit.
    rig.click_at(rig.strip_at(30.5 / 90.0));
    rig.settle_on(30);
    rig.press(Key::I);
    assert_eq!(rig.shell().editor().trim(), Some((frames(30), frames(89))));
    rig.click_at(rig.strip_at(60.5 / 90.0));
    rig.settle_on(60);
    rig.press(Key::O);
    rig.harness.run_steps(2);
    assert!(rig.harness.query_by_label("Save as new clip").is_some());
    click(&mut rig, Role::Button, "Cancel");
    rig.press(Key::O);
    assert_eq!(rig.shell().editor().trim(), Some((frames(0), frames(60))));
    rig.press(Key::Escape);

    // Cancel goes back to the old points, not to the whole clip: the sidecar still holds them.
    rig.press(Key::E);
    click(&mut rig, Role::Button, "Start one frame later");
    assert_eq!(rig.shell().editor().trim(), Some((frames(31), frames(60))));
    click(&mut rig, Role::Button, "Cancel");
    assert_eq!(rig.shell().editor().trim(), Some((frames(30), frames(60))));

    rig.press(Key::E);
    click(&mut rig, Role::Button, "Trim this clip");
    click(&mut rig, Role::Button, "Trim clip");
    rig.settle("the cut", |shell| shell.editor().frame_count() == Some(31));
    let cut = bsp_store::library::read_entry(&entry.video_path).unwrap();
    assert_eq!(cut.sidecar.trim, None, "the cut clears the old trim");
    assert_eq!(bsp_media::probe(&entry.video_path).unwrap().frames, 31, "frames 30 to 60");
    assert!(!rig.shell().editor().has_unsaved());
}

#[test]
fn the_steppers_move_a_point_one_frame_and_show_it_in_hundredths() {
    let _watchdog = Watchdog::new("trim steppers", DEADLINE);
    let mut rig = Rig::trim("trim-steppers", Labels::Off);
    let spin = |rig: &Rig, value: &str| {
        rig.harness.query_by_role_and_label(Role::SpinButton, value).is_some()
    };
    assert!(spin(&rig, "0:00.00") && spin(&rig, "0:03.00"), "the whole clip");
    assert!(rig.harness.query_by_role_and_label(Role::Label, "0:03.00").is_some(), "Length");
    for _ in 0..3 {
        click(&mut rig, Role::Button, "Start one frame later");
    }
    rig.settle_on(3);
    assert_eq!(rig.shell().editor().trim(), Some((frames(3), frames(89))));
    click(&mut rig, Role::Button, "End one frame earlier");
    rig.settle_on(88);
    assert_eq!(rig.shell().editor().trim(), Some((frames(3), frames(88))));
    assert!(spin(&rig, "0:00.10"), "frame 3 at 30 fps");
    assert!(spin(&rig, "0:02.96"), "the kept part ends with frame 88");
    assert!(rig.harness.query_by_role_and_label(Role::Label, "0:02.86").is_some(), "Length");
    assert!(rig.shell().editor().has_unsaved());
}

#[test]
fn loop_plays_the_kept_part_round_and_round_and_stops_on_its_end_without_it() {
    let _watchdog = Watchdog::new("trim loop", DEADLINE);
    let mut rig = Rig::trim("trim-loop", Labels::Off);
    rig.press(Key::L);
    rig.settle_on(30);
    rig.press(Key::I);
    rig.press(Key::L);
    rig.settle_on(60);
    rig.press(Key::O);
    click(&mut rig, Role::Button, "Loop");
    assert!(rig.shell().editor().playback().loops, "kept with the playback state");
    rig.press(Key::Space);
    rig.started();
    rig.clock.advance(TimeSpan::from_millis(1_500));
    rig.settle("the turn to the start", |shell| {
        let player = shell.editor().player();
        player.state() == PlayerState::Playing && player.position() < frames(40)
    });
    click(&mut rig, Role::Button, "Loop");
    rig.started();
    rig.clock.advance(TimeSpan::from_millis(1_500));
    rig.settle("the stop on the kept end", |shell| {
        let player = shell.editor().player();
        player.state() == PlayerState::Ready && player.position() == frames(60)
    });
}
