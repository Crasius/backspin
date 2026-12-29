//! Moves out of a storage place with no other one: to this PC, where the clips stay whatever the
//! limits of Storage say, and into a folder, whose copies a clips folder could be made of.

use std::path::PathBuf;

use bsp_addon::message::action::{DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC};
use bsp_model::settings::Settings;
use bsp_model::units::ByteSize;
use bsp_store::library::{read_entry, read_listed};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::yard::*;
use crate::app::walkthrough::{Stage, World, clips};

const FOLDER: &str = "Folder";

/// An empty folder outside the library of `world`.
fn outside(world: &World) -> PathBuf {
    let folder = world.scratch.paths().local_dir().with_file_name("nas");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The videos in `folder` and under it, by their file names.
fn videos(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(videos(&path));
        } else if path.extension().is_some_and(|kind| kind == "mp4") {
            found.push(path);
        }
    }
    found.sort();
    found
}

fn is_brought_back(yard: &Yard, n: u128) -> bool {
    read_listed(&yard.entry(n).video_path).unwrap().sidecar.brought_back
}

fn ids(stage: &Stage) -> Vec<u128> {
    let entries = stage.harness.state().library.entries().iter();
    let mut ids: Vec<u128> = entries.map(|entry| entry.id.as_u128()).collect();
    ids.sort_unstable();
    ids
}

/// Every clip of the only place that is on comes back and stays, also one that was here; the place
/// keeps its copies or loses them.
#[test]
fn clips_come_back_to_this_pc_with_only_one_place_on() {
    for deletes in [false, true] {
        let (world, yard) = (world(&format!("moving-here-{deletes}"), &[S3]), Yard::new());
        yard.clip(&world, 1, S3, true);
        yard.clip(&world, 2, S3, false);
        let (mut stage, _) = start(world, &yard, &[S3]);
        choose(&mut stage, THIS_PC, deletes);
        assert!(has(&stage, "1 clip is there already."));
        stage.audit("the window of a move to this PC");
        let (label, _) = main_button(&stage).unwrap();
        press(&mut stage, &label);
        if deletes {
            until_says(&mut stage, "Move 2 clips to this PC?");
            press(&mut stage, "Move and delete");
        }
        until_says(&mut stage, if deletes { MOVED } else { COPIED });
        stage.settle();
        let mut steps = vec![at(S3, FETCH_VIDEO, 2)];
        if deletes {
            steps.extend([at(S3, DELETE_REMOTE, 2), at(S3, DELETE_REMOTE, 1)]);
        }
        assert_eq!(yard.asked(), steps);
        for n in [1, 2] {
            let copies = if deletes { Vec::new() } else { vec![S3.to_owned()] };
            assert_eq!(yard.state(n), (true, copies));
            assert!(is_brought_back(&yard, n), "clip {n}");
            assert_eq!(moved_from(&yard, n).len(), usize::from(deletes), "not up again by itself");
        }
        stage.audit("a move to this PC that ended");
    }
}

/// The limits of Storage take nothing that came back: a budget for one clip and an age the clips are
/// past, at the app's next start, and every one is still here.
#[test]
fn no_limit_of_storage_takes_a_clip_that_came_back() {
    let (world, yard) = (world("moving-limits", &[S3]), Yard::new());
    let mut settings = Settings::default();
    settings.addons.set_enabled(bsp_model::addon::AddonId::new(S3).unwrap(), true);
    settings.storage.auto_clip_budget = ByteSize::from_bytes(16);
    settings.storage.max_age_days = Some(1);
    world.write_settings(&settings);
    for n in 1..=4 {
        let old = clips::Clip::new(n).kind(bsp_model::clip::ClipKind::Auto).days_ago(40);
        yard.put(&world, n, &old, S3, n == 1);
    }
    let (mut stage, _) = start(world, &yard, &[S3]);
    begin(&mut stage, THIS_PC, true);
    until_says(&mut stage, MOVED);
    stage.settle();
    let world = stage.into_world();

    let mut stage = world.start();
    stage.until("retention's first pass", |app| {
        !app.library.is_loading() && !app.retention.is_pending()
    });
    stage.settle();
    assert_eq!(ids(&stage), [1, 2, 3, 4]);
    assert!((1..=4).all(|n| yard.state(n).0), "each with its video");
}

/// A complete copy of every clip, and this PC as it was before.
#[test]
fn a_folder_gets_every_clip_and_this_pc_keeps_what_it_had() {
    let (world, yard) = (world("moving-folder", &[S3]), Yard::new());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, S3, false);
    let folder = outside(&world);
    let (mut stage, _) = start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
    choose(&mut stage, FOLDER, false);
    assert!(has(&stage, &folder.display().to_string()), "the window shows the folder");
    stage.audit("the window of a move to a folder");
    press(&mut stage, "Copy 2 clips");
    until_says(&mut stage, COPIED);
    stage.settle();
    assert_eq!(yard.asked(), [at(S3, FETCH_VIDEO, 2), at(S3, REMOVE_FROM_PC, 2)]);
    assert_eq!(yard.state(1), (true, vec![S3.to_owned()]));
    assert_eq!(yard.state(2), (false, vec![S3.to_owned()]));
    let copies = videos(&folder);
    assert_eq!(copies.len(), 2);
    for video in copies {
        let copy = read_entry(&video).unwrap();
        let own = yard.entry(copy.id.as_u128());
        assert_eq!(video.file_name(), own.video_path.file_name());
        assert_eq!(
            video.parent().unwrap().file_name(),
            own.video_path.parent().unwrap().file_name()
        );
        assert_eq!(std::fs::read(&video).unwrap(), clips::VIDEO);
        assert_eq!(copy.sidecar.title, own.sidecar.title);
    }
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Open folder").is_some());
    stage.audit("a move to a folder that ended");

    // The same once more: everything is there, and nothing is copied twice.
    press(&mut stage, "Close the copy");
    stage.settle();
    begin(&mut stage, FOLDER, false);
    until_says(&mut stage, COPIED);
    assert_eq!((yard.asked(), videos(&folder).len()), (Vec::<String>::new(), 2));
}

/// With the delete, a clip that is nowhere else in Backspin leaves the library, and the question
/// said so; one whose video is here stays with it.
#[test]
fn a_clip_that_is_only_in_the_folder_leaves_the_library() {
    let (world, yard) = (world("moving-folder-out", &[S3]), Yard::new());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, S3, false);
    let folder = outside(&world);
    let (mut stage, _) = start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
    choose(&mut stage, FOLDER, true);
    press(&mut stage, "Move 2 clips");
    until_says(&mut stage, "1 clip is then only in the folder and leaves your library.");
    stage.audit("the question before clips leave the library");
    press(&mut stage, "Move and delete");
    until_says(&mut stage, MOVED);
    stage.settle();
    let steps = [at(S3, FETCH_VIDEO, 2), at(S3, DELETE_REMOTE, 2), at(S3, DELETE_REMOTE, 1)];
    assert_eq!(yard.asked(), steps);
    assert_eq!(ids(&stage), [1]);
    assert_eq!(yard.state(1), (true, Vec::new()));
    let gone = yard.entry(2);
    assert!(!gone.video_path.exists() && !gone.sidecar_path.exists());
    let copies = videos(&folder);
    assert_eq!(copies.len(), 2);
    assert!(copies.iter().all(|video| read_entry(video).unwrap().sidecar.copies.is_empty()));
}

/// The settings of `world` with the limits of Storage every clip here is past, by age and by budget.
fn limit_storage(world: &World) {
    let mut settings = Settings::default();
    settings.addons.set_enabled(bsp_model::addon::AddonId::new(S3).unwrap(), true);
    settings.storage.auto_clip_budget = ByteSize::from_bytes(16);
    settings.storage.max_age_days = Some(1);
    world.write_settings(&settings);
}

fn until_limits_ran(stage: &mut Stage) {
    stage.until("retention's first pass", |app| {
        !app.library.is_loading() && !app.retention.is_pending()
    });
    stage.settle();
}

/// The auto clip `n` that every limit would take.
fn old_clip(n: u128) -> clips::Clip {
    clips::Clip::new(n).kind(bsp_model::clip::ClipKind::Auto).days_ago(40)
}

/// A video that was here before its clip went to a folder is the last one in the library once the
/// place's copy is gone: no limit takes it later.
#[test]
fn no_limit_takes_the_video_that_stays_after_a_move_to_a_folder() {
    let (world, yard) = (world("moving-folder-limits", &[S3]), Yard::new());
    yard.put(&world, 1, &old_clip(1), S3, true);
    let folder = outside(&world);
    let (mut stage, _) = start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
    begin(&mut stage, FOLDER, true);
    until_says(&mut stage, MOVED);
    press(&mut stage, "Close the move");
    stage.settle();
    let world = stage.into_world();
    limit_storage(&world);
    let mut stage = world.start();
    until_limits_ran(&mut stage);
    assert_eq!((ids(&stage), yard.entry(1).video_path.exists()), (vec![1], true));
}

/// The place's copy is gone and the folder went before the fetched video could leave: the limits
/// leave the video alone while the move holds, and also once the user stopped and closed it.
#[test]
fn no_limit_takes_a_fetched_video_nothing_stands_for() {
    let (world, yard) = (world("moving-fetched-limits", &[S3]), Yard::new());
    yard.put(&world, 1, &old_clip(1), S3, true);
    let id = yard.entry(1).id;
    yard.act(S3, DELETE_REMOTE, &id.to_string());
    let run = serde_json::json!({
        "from": S3, "to": { "folder": outside(&world).join("gone") }, "delete": true, "clips": 1,
        "bytes": 16, "current": id, "fetched": [id],
    });
    std::fs::create_dir_all(world.scratch.paths().local_dir()).unwrap();
    std::fs::write(world.scratch.paths().clip_move_file(), run.to_string()).unwrap();
    limit_storage(&world);
    let (mut stage, _) = start(world, &yard, &[S3]);
    until_limits_ran(&mut stage);
    assert!(yard.entry(1).video_path.exists(), "the move still has it");
    until_says(&mut stage, "gone cannot be reached. Connect it, then go on.");
    press(&mut stage, STOP);
    until_says(&mut stage, STOPPED);
    press(&mut stage, "Close the move");
    stage.settle();

    let mut stage = stage.into_world().start();
    until_limits_ran(&mut stage);
    assert_eq!((ids(&stage), yard.entry(1).video_path.exists()), (vec![1], true));
}

/// The app goes at each job of the add-on, its effect on the disk or not, and starts again: no clip
/// is lost, and the move ends as one that was never cut off.
#[test]
fn a_move_out_goes_on_after_the_app_was_gone() {
    for goal in [THIS_PC, FOLDER] {
        for (cut, has_effect) in [(1, true), (1, false), (2, true), (2, false)] {
            let (world, yard) = (world(&format!("moving-out-{cut}"), &[S3]), Yard::new());
            yard.clip(&world, 1, S3, false);
            yard.mood().cut = Some((cut, has_effect));
            let folder = outside(&world);
            let (mut stage, _) = start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
            begin(&mut stage, goal, true);
            stage.until_outside("the cut", || yard.log.lock().unwrap().len() >= cut);
            let world = stage.into_world();
            *yard.mood() = Mood::default();

            let (mut stage, _) = start(world, &yard, &[S3]);
            until_says(&mut stage, MOVED);
            stage.settle();
            let name = format!("{goal}, {cut}, {has_effect}");
            assert!(has(&stage, "1 of 1 clip"), "{name}");
            assert!(!yard.has(S3, 1), "{name}");
            if goal == THIS_PC {
                assert_eq!(yard.state(1), (true, Vec::new()), "{name}");
            } else {
                assert_eq!((videos(&folder).len(), ids(&stage).len()), (1, 0), "{name}");
            }
        }
    }
}

/// The app went after the last clip left the library for its folder and before that was counted: it
/// counts as moved, not as lost.
#[test]
fn a_clip_that_left_for_its_folder_counts_after_the_app_was_gone() {
    let (world, yard) = (world("moving-left-out", &[S3]), Yard::new());
    let folder = outside(&world);
    let id = bsp_model::ids::ClipId::from_u128(1);
    let run = serde_json::json!({
        "from": S3, "to": { "folder": folder }, "delete": true, "clips": 1, "bytes": 16,
        "current": id, "fetched": [id], "leaving": [id, 16],
    });
    std::fs::create_dir_all(world.scratch.paths().local_dir()).unwrap();
    std::fs::write(world.scratch.paths().clip_move_file(), run.to_string()).unwrap();
    let (mut stage, _) = start(world, &yard, &[S3]);
    until_says(&mut stage, MOVED);
    assert!(has(&stage, "1 of 1 clip"));
}

/// A folder that goes under the move holds it with the reason; "Continue" goes on once it is back.
/// A stop puts the fetched video away.
#[test]
fn a_folder_that_is_away_holds_the_move() {
    let (world, yard) = (world("moving-folder-away", &[S3]), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 1));
    let folder = outside(&world);
    let (mut stage, _) = start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
    begin(&mut stage, FOLDER, true);
    until_hangs(&mut stage, &yard);
    press(&mut stage, STOP);
    until_says(&mut stage, STOPPED);
    assert_eq!(yard.state(1), (false, vec![S3.to_owned()]));
    std::fs::remove_dir(&folder).unwrap();
    yard.mood().hangs = None;
    yard.asked();
    press(&mut stage, GO_ON);
    until_says(&mut stage, "nas cannot be reached. Connect it, then go on.");
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    stage.audit("a move whose folder is away");
    std::fs::create_dir(&folder).unwrap();
    press(&mut stage, GO_ON);
    until_says(&mut stage, MOVED);
    assert_eq!(videos(&folder).len(), 1);
}

/// A clip that was cut here since: the copy at the place is of another video and stays.
#[test]
fn a_copy_of_another_video_is_not_deleted_for_the_one_here() {
    let (world, yard) = (world("moving-differs", &[S3]), Yard::new());
    yard.clip(&world, 1, S3, true);
    std::fs::write(&yard.entry(1).video_path, b"cut since").unwrap();
    let (mut stage, _) = start(world, &yard, &[S3]);
    begin(&mut stage, THIS_PC, true);
    until_says(&mut stage, "was changed since, so the copy in Private Cloud stays.");
    assert_eq!((yard.asked(), yard.has(S3, 1)), (Vec::<String>::new(), true));
}
