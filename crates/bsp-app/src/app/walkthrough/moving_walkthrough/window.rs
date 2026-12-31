//! The choice before a move: the card on the page, what stands in the way of a goal and the button
//! that solves it, the places as tiles, a second move, and the settings' search.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use backspin_contract::moving::{MoveAsk, MoveStand, MoveTo};
use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::status::{Activity, Status};
use bsp_model::addon::AddonId;
use bsp_model::units::ByteSize;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use ui_base::platform::PickedFolder;

use super::yard::*;
use crate::app::nav::{Page, Section};

/// What this PC has free in [`room_for_the_clips_is_asked_for_again`].
static FREE: AtomicU64 = AtomicU64::new(0);

#[expect(clippy::unnecessary_wraps, reason = "the seam's type")]
fn free(_: &Path) -> io::Result<ByteSize> {
    Ok(ByteSize::from_bytes(FREE.load(Ordering::SeqCst)))
}

/// Too little room on this PC stops the move with the numbers, and "Choose folder…" beside it leads out.
/// The user makes room in Explorer and comes back: the window asks again by itself.
#[test]
fn room_for_the_clips_is_asked_for_again() {
    let (world, yard) = (world("moving-room"), Yard::default());
    yard.clip(&world, 1, S3, false);
    FREE.store(GB, Ordering::SeqCst);
    let (mut stage, _dials, _host) =
        start_with(world, &yard, &[S3], |parts| parts.free_space = free);
    choose(&mut stage, THIS_PC, false);
    until_says(&mut stage, "Too little space: This PC has 1\u{a0}GB free");
    assert_eq!(main_button(&stage), Some(("Copy 1 clip".to_owned(), false)));
    stage.audit("too little room on this PC");
    FREE.store(20 * GB, Ordering::SeqCst);
    stage.harness.event(egui::Event::WindowFocused(false));
    stage.harness.input_mut().focused = false;
    stage.harness.step();
    stage.harness.input_mut().focused = true;
    stage.until_drawn("the room", |stage| main_button(stage).is_some_and(|(_, can)| can));
    assert_eq!(tile(&stage, THIS_PC).unwrap(), "This PC, 20\u{a0}GB free");
}

/// The library's own folder, one in it and one above it are no goal, and neither is one that is
/// away; "Choose folder…" takes another one.
#[test]
fn the_library_is_no_goal() {
    for (name, says) in [
        ("clips", "Your clips folder is in there or around it."),
        ("away", "This folder cannot be reached."),
    ] {
        let (world, yard) = (world(&format!("moving-goal-{name}")), Yard::default());
        yard.clip(&world, 1, S3, false);
        let paths = world.scratch.paths();
        let folder: PathBuf = match name {
            "clips" => paths.clips_dir().to_path_buf(),
            _ => paths.local_dir().with_file_name(name),
        };
        let (mut stage, _dials, _host) =
            start_with(world, &yard, &[S3], |parts| picks(parts, &folder));
        choose(&mut stage, "Folder", false);
        until_says(&mut stage, says);
        assert_eq!(main_button(&stage), Some(("Copy 1 clip".to_owned(), false)));
        assert!(
            stage.harness.query_by_role_and_label(Role::Button, "Choose folder\u{2026}").is_some()
        );
        stage.audit("a folder that is no goal");
    }
}

/// The folder picker closed without a folder: the window stays on the folder, says that none is
/// chosen and starts nothing; its button asks again.
#[test]
fn a_folder_that_was_not_picked_starts_nothing() {
    let (world, yard) = (world("moving-unpicked"), Yard::default());
    yard.clip(&world, 1, S3, false);
    let folder = world.scratch.paths().local_dir().with_file_name("nas");
    std::fs::create_dir_all(&folder).unwrap();
    let asked = std::sync::atomic::AtomicBool::new(false);
    let (mut stage, _dials, _host) = start_with(world, &yard, &[S3], |parts| {
        parts.pick_folder = Box::new(move |_, _| {
            let (answer, answered) = std::sync::mpsc::channel();
            let is_again = asked.swap(true, Ordering::SeqCst);
            let chosen = PickedFolder::Chosen(folder.clone());
            answer.send(if is_again { chosen } else { PickedFolder::Cancelled }).unwrap();
            answered
        });
    });
    choose(&mut stage, "Folder", false);
    assert!(has(&stage, "No folder chosen yet"));
    assert_eq!(main_button(&stage), Some(("Copy 1 clip".to_owned(), false)));
    press(&mut stage, "Choose folder\u{2026}");
    stage.until_drawn("the folder", |stage| main_button(stage).is_some_and(|(_, can)| can));
}

/// Regression: a clip that is only in the bucket the storage led to before was counted along, and the move
/// failed at it or sent it from here though nobody asked for that. The count follows the bucket.
#[test]
fn clips_in_a_bucket_the_storage_left_are_not_counted() {
    let (world, yard) = (world("moving-bucket"), Yard::default());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, SHARE, true);
    yard.record_at(&yard.entry(2), (S3, "before"), true);
    let (mut stage, dials, _host) = start(world, &yard, &[S3, CLOUD]);
    let leads_to = |target: &str| {
        let target = Some(target.to_owned());
        FromStorage::Status(Status { activity: Activity::Waiting, target, ..Status::default() })
    };
    dials.of(S3).push(leads_to("main"));
    stage.settle();
    choose(&mut stage, CLOUD_NAME, false);
    let one = Some(("Copy 1 clip".to_owned(), true));
    stage.until_drawn("the one there", |stage| main_button(stage) == one);
    dials.of(S3).push(leads_to("nowhere"));
    stage.until_drawn("none", |stage| main_button(stage) != one);
}

/// Every other storage place is a tile: one that is on says how it stands, one that is off or not
/// set up leads to where the user changes that. A place that stopped has the button that starts it.
#[test]
fn the_other_places_are_offered_as_they_stand() {
    let (world, yard) = (world("moving-tiles"), Yard::default());
    yard.clip(&world, 1, S3, false);
    yard.off.lock().unwrap().push(SHARE);
    let (mut stage, dials, _host) = start(world, &yard, &[S3, CLOUD, SHARE]);
    let not_set_up = Status { activity: Activity::Off, ..Status::default() };
    dials.of(CLOUD).push(FromStorage::Status(not_set_up));
    stage.settle();
    press(&mut stage, OPEN);
    stage.settle();
    assert_eq!(tile(&stage, CLOUD_NAME).unwrap(), "Backspin Cloud, Set up");
    assert_eq!(tile(&stage, SHARE_NAME).unwrap(), "Network (NAS), Set up");
    assert!(tile(&stage, "Private Cloud").is_none(), "the clips are there");
    stage.audit("the places as tiles");
    pick(&mut stage, CLOUD_NAME);
    assert_eq!(stage.harness.state().history.current(), page(&mut stage, CLOUD));
    open_page(&mut stage, S3);
    press(&mut stage, OPEN);
    stage.settle();
    pick(&mut stage, SHARE_NAME);
    assert_eq!(stage.harness.state().history.current(), Page::Addons);

    open_page(&mut stage, S3);
    dials.of(CLOUD).push(FromStorage::Status(Status::default()));
    dials.of(CLOUD).kill();
    press(&mut stage, OPEN);
    until_says(&mut stage, "Backspin Cloud, Does not work");
    pick(&mut stage, CLOUD_NAME);
    until_says(&mut stage, "Backspin Cloud stopped.");
    press(&mut stage, "Start again Backspin Cloud");
    stage.until_drawn("the place", |stage| main_button(stage).is_some_and(|(_, can)| can));
}

/// A place that is on and was never set up has no engine and no status to ask: its tile says "Set
/// up" too and leads to its page.
#[test]
fn a_place_that_was_never_set_up_leads_to_its_page() {
    let (world, yard) = (world("moving-unset"), Yard::default());
    yard.clip(&world, 1, S3, false);
    yard.unset.lock().unwrap().push(SHARE);
    let (mut stage, _dials, _host) = start(world, &yard, &[S3, SHARE]);
    press(&mut stage, OPEN);
    stage.settle();
    assert_eq!(tile(&stage, SHARE_NAME).unwrap(), "Network (NAS), Set up");
    pick(&mut stage, SHARE_NAME);
    assert_eq!(stage.harness.state().history.current(), page(&mut stage, SHARE));
}

/// The clips can come from another place that holds some, and then that one is no goal.
#[test]
fn the_source_can_be_changed() {
    let (world, yard) = (world("moving-source"), Yard::default());
    yard.clip(&world, 1, S3, false);
    yard.clip(&world, 2, CLOUD, false);
    yard.clip(&world, 3, CLOUD, false);
    let (mut stage, _dials, host) = start(world, &yard, &[S3, CLOUD]);
    choose(&mut stage, CLOUD_NAME, false);
    press(&mut stage, "Take the clips from another place");
    stage.settle();
    stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, CLOUD_NAME).click();
    stage.settle();
    assert!(tile(&stage, CLOUD_NAME).is_none() && tile(&stage, "Private Cloud").is_some());
    assert_eq!(main_button(&stage).unwrap().0, "Copy 2 clips");
    // The move shows on the pages of its places, so the start leads there.
    press(&mut stage, "Copy 2 clips");
    stage.settle();
    assert_eq!(stage.harness.state().history.current(), page(&mut stage, CLOUD));
    let asked = asked(&host);
    let here = way(CLOUD, MoveTo::ThisPc, false);
    let is_it = |own: &MoveAsk| matches!(own, MoveAsk::Start(own, clips) if *own == here && clips.len() == 2);
    assert!(asked.len() == 1 && is_it(&asked[0]), "{asked:?}");
}

/// One move at a time, and a button pressed twice does nothing twice.
#[test]
fn a_second_move_waits_for_the_first() {
    let (world, yard) = (world("moving-second"), Yard::default());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, SHARE, true);
    let (mut stage, _dials, host) = start(world, &yard, &[S3, CLOUD, SHARE]);
    choose(&mut stage, CLOUD_NAME, false);
    let main = stage.harness.get_by_role_and_label(Role::Button, "Copy 1 clip");
    main.click();
    main.click();
    stage.settle();
    assert_eq!(asked(&host).len(), 1);
    let going = state(way(S3, to_storage(CLOUD), false), 1, MoveStand::Goes);
    says(&mut stage, &host, Some(going));
    open_page(&mut stage, SHARE);
    press(&mut stage, OPEN);
    until_says(&mut stage, "Other clips are still on their way.");
    assert!(!main_button(&stage).unwrap().1);
    press(&mut stage, "Show");
    stage.settle();
    assert_eq!(stage.harness.state().history.current(), page(&mut stage, S3));
    assert!(has(&stage, "0 of 1 clip"));
}

/// The search of the settings finds it by the words a user has for it, in the language in use or in
/// English, and leads to the page of the place that holds the clips, else to the Add-ons page.
#[test]
fn the_search_leads_to_the_place_that_holds_the_clips() {
    let words = ["move", "migrate", "transfer", "download all", "export", "NAS", "cancel"];
    for on in [&[S3, CLOUD][..], &[]] {
        let world = world(&format!("moving-search-{}", on.len()));
        let yard = Yard::default();
        yard.clip(&world, 1, CLOUD, false);
        let known: Vec<&'static str> = [S3, CLOUD].into();
        let mut stage = if on.is_empty() {
            let mut stage = world.start();
            stage.settle();
            stage
        } else {
            start(world, &yard, &known).0
        };
        for word in words {
            stage.open(Page::Settings(Section::Storage));
            word.clone_into(&mut stage.harness.state_mut().settings_query);
            stage.settle();
            let shown = stage.harness.query_by_role_and_label(Role::Button, "Open Move clips");
            shown.unwrap_or_else(|| panic!("{word}")).click();
            stage.settle();
            let page = if on.is_empty() { Page::Addons } else { page(&mut stage, CLOUD) };
            assert_eq!(stage.harness.state().history.current(), page, "{word}");
        }
        if !on.is_empty() {
            stage.open(Page::Settings(Section::Storage));
            "migrate".clone_into(&mut stage.harness.state_mut().settings_query);
            stage.settle();
            let item = |name| stage.harness.query_by_role_and_label(Role::Button, name).is_some();
            assert!(item("Backspin Cloud") && !item("Private Cloud"), "the sidebar keeps its page");
            stage.audit("the search for a move");
        }
    }
}

/// A place that no clip is in has the quiet line and no button; Storage has no card of its own any
/// more.
#[test]
fn a_place_without_clips_offers_no_move() {
    let (world, yard) = (world("moving-none"), Yard::default());
    yard.clip(&world, 1, CLOUD, false);
    let (mut stage, _dials, _host) = start(world, &yard, &[S3, CLOUD]);
    assert!(has(&stage, "No clips stored here yet."));
    assert!(stage.harness.query_by_role_and_label(Role::Button, OPEN).is_none());
    stage.open(Page::Settings(Section::Storage));
    assert!(!has(&stage, "Move clips"));
    let addon = AddonId::new(CLOUD).unwrap();
    assert_eq!(stage.harness.state().addons_kept.storage.fullest(), Some(&addon));
}

/// Regression: a first place that may not delete said so only after whole copies of three clips.
#[test]
fn a_place_that_may_not_delete_takes_no_move_that_deletes() {
    let (world, yard) = (world("moving-no-right"), Yard::default());
    yard.clip(&world, 1, S3, false);
    let (mut stage, dials, _host) = start(world, &yard, &[S3, CLOUD]);
    let status =
        Status { activity: Activity::Waiting, can_delete: Some(false), ..Status::default() };
    dials.of(S3).push(FromStorage::Status(status));
    stage.settle();
    choose(&mut stage, CLOUD_NAME, true);
    until_says(&mut stage, "Backspin may not delete there.");
    stage.audit("a move without the right to delete");
    assert_eq!(main_button(&stage), Some(("Move 1 clip".to_owned(), false)));
    // The button at the end of the line solves it.
    press(&mut stage, "Keep");
    stage.settle();
    assert_eq!(main_button(&stage), Some(("Copy 1 clip".to_owned(), true)));
}
