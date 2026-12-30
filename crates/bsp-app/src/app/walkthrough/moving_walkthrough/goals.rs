//! Moves out of a storage place with no other one: to this PC, and into a folder. And the limits of
//! Storage, which leave the clips of a move alone.

use std::path::PathBuf;

use backspin_contract::clip::ClipId as TheirId;
use backspin_contract::moving::{MoveAsk, MoveStand, MoveState, MoveTo};
use bsp_model::addon::AddonId;
use bsp_model::settings::Settings;
use bsp_model::units::ByteSize;
use bsp_store::library::clip_move::order::{self, Goes, Order, Stand};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::yard::*;
use crate::app::walkthrough::{World, clips};

const FOLDER: &str = "Folder";

/// An empty folder outside the library of `world`.
fn outside(world: &World) -> PathBuf {
    let folder = world.scratch.paths().local_dir().with_file_name("nas");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Every clip of the only place that is on goes back, also one that is here; with the delete, the
/// question says what goes when.
#[test]
fn clips_come_back_to_this_pc_with_only_one_place_on() {
    let (world, yard) = (world("moving-here"), Yard::default());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, S3, false);
    let (mut stage, _dials, host) = start(world, &yard, &[S3]);
    choose(&mut stage, THIS_PC, true);
    assert!(has(&stage, "1 clip is there already."));
    stage.audit("the window of a move to this PC");
    press(&mut stage, "Move 2 clips");
    until_says(&mut stage, "Move 2 clips to this PC?");
    press(&mut stage, "Move and delete");
    stage.settle();
    let both = vec![(TheirId(2), SIZE), (TheirId(1), SIZE)];
    let here = way(S3, MoveTo::ThisPc, true);
    assert_eq!(asked(&host), [MoveAsk::Start(here.clone(), both)]);
    let done = MoveState { done: 2, done_bytes: 32, ..state(here, 2, MoveStand::Ended) };
    says(&mut stage, &host, Some(done));
    assert!(has(&stage, "2 clips are on this PC now.") && has(&stage, MOVED));
    stage.audit("a move to this PC that ended");
}

/// The window shows the folder and the question the clips that are nowhere else afterwards; the end
/// leads to the folder.
#[test]
fn clips_go_into_a_folder_and_the_question_says_which_leave_the_library() {
    let (world, yard) = (world("moving-folder"), Yard::default());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, S3, false);
    let folder = outside(&world);
    let (mut stage, _dials, host) = start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
    choose(&mut stage, FOLDER, true);
    assert!(has(&stage, &folder.display().to_string()), "the window shows the folder");
    stage.audit("the window of a move to a folder");
    press(&mut stage, "Move 2 clips");
    until_says(&mut stage, "1 clip is then only in the folder and leaves your library.");
    stage.audit("the question before clips leave the library");
    press(&mut stage, "Move and delete");
    stage.settle();
    let into = way(S3, MoveTo::Folder(folder.display().to_string()), true);
    let asked = asked(&host);
    assert!(matches!(&asked[..], [MoveAsk::Start(way, clips)] if *way == into && clips.len() == 2));
    let done = MoveState { done: 2, done_bytes: 32, ..state(into, 2, MoveStand::Ended) };
    says(&mut stage, &host, Some(done));
    assert!(has(&stage, "Moved 2 clips to nas."));
    assert!(stage.harness.query_by_role_and_label(Role::Button, "Open folder").is_some());
    stage.audit("a move to a folder that ended");
}

/// A budget for one clip and an age the clips are past, at the start of the app: the clips a move has
/// before it stay, and the others go.
#[test]
fn no_limit_of_storage_takes_a_clip_of_a_move() {
    let (world, yard) = (world("moving-limits"), Yard::default());
    let mut settings = Settings::default();
    settings.storage.auto_clip_budget = ByteSize::from_bytes(SIZE);
    settings.storage.max_age_days = Some(1);
    world.write_settings(&settings);
    for n in 1..=3 {
        let old = clips::Clip::new(n).kind(bsp_model::clip::ClipKind::Auto).days_ago(40);
        yard.put(&world, n, &old, S3, true);
    }
    let paths = world.scratch.paths();
    std::fs::create_dir_all(paths.local_dir()).unwrap();
    let (from, list) = (AddonId::new(S3).unwrap(), vec![(yard.entry(1).id, SIZE)]);
    let own = Order { from, to: Goes::THIS_PC, delete: true, list, stand: Stand::Goes };
    order::save(&paths.clip_move_file(), Some(&own)).unwrap();
    let (mut stage, _dials, _host) = start(world, &yard, &[S3]);
    stage.until("retention's first pass", |app| {
        !app.library.is_loading() && !app.retention.is_pending()
    });
    stage.settle();
    let is_here = [1, 2, 3].map(|n| yard.entry(n).video_path.exists());
    assert_eq!(is_here, [true, false, false]);
}
