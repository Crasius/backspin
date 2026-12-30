//! Moving clips from the page of a storage add-on, against add-ons in memory that change the clips'
//! real files as the shipped ones do ([`Yard`]). Here: from one storage place to another, S3 to
//! Backspin Cloud with the delete, Backspin Cloud to the NAS without; the app gone after each step
//! and before each step's effect, then started again; a full place, a clip that fails, places that
//! fail, Stop, a game, a place that ends. `goals` has the moves to this PC and to a folder,
//! `window` the choice before a move, `hard` whether everything fits, `faults` the moves that something disturbs. What the clips'
//! files say and what the places hold are two things ([`Yard::there`]), as with the shipped add-ons.
//! After every change an add-on makes, the clip has its video or an object in a place
//! ([`Yard::act`]). With `BSP_SHOTS` set, `shots` has the page and the window in their states.

mod faults;
mod goals;
mod hard;
mod moving_measure;
mod shots;
mod window;
pub(super) mod yard;

use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_ipc::storage::message::status::{Activity, Space, Status};
use bsp_model::ids::ClipId;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use self::yard::*;
use super::Stage;
use super::recorder::buffering;
use crate::app::addons::link::LinkState;
use crate::app::addons::moving::holds;

const DELETING: [&str; 5] = [
    "cloud-s3 fetch_video 1",
    "backspin-cloud upload_now 1",
    "backspin-cloud check_copy 1",
    "cloud-s3 delete_remote 1",
    "backspin-cloud remove_from_pc 1",
];

#[test]
fn clips_go_from_s3_to_backspin_cloud_and_leave_s3_once_they_are_checked() {
    let (world, yard) = (world("moving-s3-cloud"), Yard::new());
    yard.clip(&world, 2, S3, false);
    yard.clip(&world, 1, S3, true);
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    let space = Space { used: 0, limit: 250 * GB, full: false };
    let status = Status { activity: Activity::Waiting, space: Some(space), ..Status::default() };
    dials.of(CLOUD).push(FromStorage::Status(status));
    stage.settle();
    assert!(has(&stage, "2 clips, 32\u{a0}B"), "the card says what is there");
    choose(&mut stage, CLOUD_NAME, false);
    assert!(has(&stage, "Clips in Private Cloud"));
    assert_eq!(tile(&stage, CLOUD_NAME).unwrap(), "Backspin Cloud, 250\u{a0}GB free");
    assert_eq!(main_button(&stage), Some(("Copy 2 clips".to_owned(), true)));
    assert!(stage.harness.query_by_label_contains("add-on").is_none(), "the user reads of places");
    stage.audit("the window of a move");
    press(&mut stage, "Cancel");
    stage.settle();
    choose(&mut stage, CLOUD_NAME, true);
    press(&mut stage, "Move 2 clips");
    stage.settle();
    assert!(has(&stage, "is deleted for good") && yard.asked().is_empty(), "it asks first");
    stage.audit("the question before a move that deletes");
    press(&mut stage, "Cancel");
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    press(&mut stage, "Move 2 clips");
    press(&mut stage, "Move and delete");
    until_says(&mut stage, MOVED);
    stage.settle();
    // Oldest first; the video that was on this PC is neither fetched nor removed.
    let first = [
        at(S3, FETCH_VIDEO, 2),
        at(CLOUD, UPLOAD_NOW, 2),
        at(CLOUD, CHECK_COPY, 2),
        at(S3, DELETE_REMOTE, 2),
        at(CLOUD, REMOVE_FROM_PC, 2),
        at(CLOUD, UPLOAD_NOW, 1),
        at(CLOUD, CHECK_COPY, 1),
        at(S3, DELETE_REMOTE, 1),
    ];
    assert_eq!(yard.asked(), first);
    assert_eq!(yard.state(1), (true, vec![CLOUD.to_owned()]));
    assert_eq!(yard.state(2), (false, vec![CLOUD.to_owned()]));
    assert_eq!((moved_from(&yard, 1), moved_from(&yard, 2)), (vec![S3.into()], vec![S3.into()]));
    assert!(has(&stage, "2 of 2 clips"));
    stage.audit("a move that ended");
    // The end stands on both places' pages until the user closes it.
    open_page(&mut stage, CLOUD);
    assert!(has(&stage, MOVED));
    press(&mut stage, "Close the move");
    until_says(&mut stage, "2 clips, 32\u{a0}B");
    open_page(&mut stage, S3);
    until_says(&mut stage, "No clips stored here yet.");
}

#[test]
fn clips_go_from_backspin_cloud_to_the_nas_and_both_keep_them() {
    let (world, yard) = (world("moving-cloud-nas"), Yard::new());
    yard.clip(&world, 1, CLOUD, false);
    let (mut stage, _) = start(world, &yard, &[CLOUD, SHARE]);
    begin(&mut stage, SHARE_NAME, false);
    until_says(&mut stage, COPIED);
    stage.settle();
    let steps = [at(CLOUD, FETCH_VIDEO, 1), at(SHARE, UPLOAD_NOW, 1), at(SHARE, REMOVE_FROM_PC, 1)];
    assert_eq!(yard.asked(), steps);
    let (is_here, mut places) = yard.state(1);
    places.sort();
    assert_eq!((is_here, places), (false, vec![CLOUD.to_owned(), SHARE.to_owned()]));
    assert_eq!(moved_from(&yard, 1), [""; 0]);
}

/// The app goes at each step, its effect on the disk or not, and starts again: the move goes on by
/// itself, does no step twice whose effect came but the check, whose answer went with the app, and
/// ends as one that was never cut off.
#[test]
fn a_move_goes_on_after_the_app_was_gone_at_any_step() {
    for cut in 1..=DELETING.len() {
        for has_effect in [true, false] {
            let name = format!("moving-cut-{cut}-{has_effect}");
            let (world, yard) = (world(&name), Yard::new());
            yard.clip(&world, 1, S3, false);
            yard.mood().cut = Some((cut, has_effect));
            let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
            begin(&mut stage, CLOUD_NAME, true);
            stage.until_outside("the cut", || yard.log.lock().unwrap().len() >= cut);
            let world = stage.into_world();
            assert_eq!(yard.asked(), DELETING[..cut]);
            *yard.mood() = Mood::default();

            let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
            until_says(&mut stage, MOVED);
            stage.settle();
            let next = if has_effect { cut } else { cut - 1 };
            let is_delete = DELETING.get(next).is_some_and(|step| step.contains(DELETE_REMOTE));
            let rest = if is_delete { next - 1 } else { next };
            assert_eq!(yard.asked(), DELETING[rest..], "{name}");
            assert_eq!(yard.state(1), (false, vec![CLOUD.to_owned()]), "{name}");
            assert!(has(&stage, "1 of 1 clip"), "{name}");
        }
    }
}

#[test]
fn a_place_without_the_room_takes_no_move() {
    let (world, yard) = (world("moving-full"), Yard::new());
    yard.clip(&world, 1, S3, false);
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    let status = |used| Status {
        activity: Activity::Waiting,
        space: Some(Space { used, limit: 250 * GB, full: false }),
        ..Status::default()
    };
    dials.of(CLOUD).push(FromStorage::Status(status(250 * GB - 10)));
    stage.settle();
    choose(&mut stage, CLOUD_NAME, false);
    let little = "Too little space: Backspin Cloud has 10\u{a0}B free, and this needs 16\u{a0}B.";
    until_says(&mut stage, little);
    stage.audit("a place without the room");
    assert_eq!(main_button(&stage), Some(("Copy 1 clip".to_owned(), false)));

    // It fills up after the start: the move holds before it fetches the next clip.
    dials.of(CLOUD).push(FromStorage::Status(status(0)));
    stage.settle();
    yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 1));
    press(&mut stage, "Copy 1 clip");
    until_hangs(&mut stage, &yard);
    dials.of(CLOUD).push(FromStorage::Status(status(250 * GB)));
    press(&mut stage, STOP_COPY);
    until_says(&mut stage, STOPPED);
    yard.mood().hangs = None;
    yard.asked();
    press(&mut stage, GO_ON_COPY);
    until_says(&mut stage, "Backspin Cloud has 0\u{a0}B free, and the next clip needs 16\u{a0}B.");
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    dials.of(CLOUD).push(FromStorage::Status(status(0)));
    press(&mut stage, GO_ON_COPY);
    until_says(&mut stage, COPIED);
}

/// A clip that fails leaves no fetched video behind, its reason shows, and the next one goes on;
/// "Try again" moves it.
#[test]
fn a_clip_that_fails_does_not_end_the_move() {
    let (world, yard) = (world("moving-failed"), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.clip(&world, 2, S3, false);
    yard.mood().fails.insert(at(CLOUD, UPLOAD_NOW, 2), "Backspin Cloud refused the file.");
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    until_says(&mut stage, "1 clip was not moved.");
    stage.settle();
    assert!(has(&stage, "\u{201c}Round 2\u{201d}: Backspin Cloud refused the file."));
    assert!(has(&stage, "1 of 2 clips"));
    let asked = yard.asked();
    // The other one was fetched while this one went up.
    let second = [
        at(S3, FETCH_VIDEO, 2),
        at(CLOUD, UPLOAD_NOW, 2),
        at(S3, FETCH_VIDEO, 1),
        at(S3, REMOVE_FROM_PC, 2),
    ];
    assert_eq!(asked[..4], second);
    assert_eq!(asked[4..], DELETING[1..]);
    assert_eq!(yard.state(2), (false, vec![S3.to_owned()]), "as it was");
    assert_eq!(moved_from(&yard, 2), [""; 0]);
    stage.audit("a move with a failed clip");
    yard.mood().fails.clear();
    press(&mut stage, "Try again: move clips");
    until_says(&mut stage, MOVED);
    assert_eq!(yard.state(2), (false, vec![CLOUD.to_owned()]));
}

#[test]
fn three_failures_in_a_row_hold_the_move_until_the_user_goes_on() {
    let (world, yard) = (world("moving-held"), Yard::new());
    for n in 1..=4 {
        yard.clip(&world, n, S3, false);
        yard.mood().fails.insert(at(S3, FETCH_VIDEO, n), "The bucket did not answer.");
    }
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, false);
    until_says(&mut stage, "3 clips in a row were not copied.");
    stage.settle();
    assert!(has(&stage, "Round 3\u{201d}: The bucket did not answer."));
    assert_eq!(yard.asked().len(), 3, "the fourth is not tried");
    yard.mood().fails.clear();
    press(&mut stage, GO_ON_COPY);
    until_says(&mut stage, COPIED);
    assert!((1..=4).all(|n| yard.state(n).1.len() == 2));
}

/// A delete that fails twice fails the clip: both places hold it, and its fetched video is gone.
#[test]
fn a_delete_that_fails_leaves_both_copies() {
    let (world, yard) = (world("moving-delete"), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().fails.insert(at(S3, DELETE_REMOTE, 1), "The key may not delete.");
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    until_says(&mut stage, "The key may not delete.");
    stage.settle();
    let deletes = yard.asked().iter().filter(|asked| asked.contains(DELETE_REMOTE)).count();
    assert_eq!(deletes, 2);
    let (is_here, copies) = yard.state(1);
    assert_eq!((is_here, copies.len()), (false, 2));
    assert_eq!(moved_from(&yard, 1), [""; 0], "S3 keeps its copy, so its own rules hold again");
}

/// Stop while the video is fetched and while it uploads: the clip is as it was, and "Continue"
/// moves it.
#[test]
fn stop_puts_the_clip_away_and_continue_goes_on() {
    for (name, hang) in [("fetch", at(S3, FETCH_VIDEO, 1)), ("upload", at(CLOUD, UPLOAD_NOW, 1))] {
        let world = world(&format!("moving-stop-{name}"));
        let yard = Yard::new();
        yard.clip(&world, 1, S3, false);
        yard.mood().hangs = Some(hang);
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        begin(&mut stage, CLOUD_NAME, true);
        until_hangs(&mut stage, &yard);
        press(&mut stage, STOP);
        until_says(&mut stage, STOPPED);
        stage.settle();
        assert_eq!(yard.state(1), (false, vec![S3.to_owned()]), "{name}");
        assert!(!yard.asked().contains(&at(S3, DELETE_REMOTE, 1)), "{name}");
        let world = stage.into_world();
        *yard.mood() = Mood::default();

        // A stopped move does not go on by itself, not after a restart either.
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        assert_eq!(yard.asked(), [""; 0], "{name}");
        press(&mut stage, GO_ON);
        until_says(&mut stage, MOVED);
        assert_eq!(yard.state(1), (false, vec![CLOUD.to_owned()]), "{name}");
    }
}

/// While a clip goes up the next one is fetched, and only that one; both are the move's alone. Stop
/// puts both away.
#[test]
fn the_next_clip_is_fetched_while_one_goes_up() {
    let (world, yard) = (world("moving-ahead"), Yard::new());
    for n in 1..=3 {
        yard.clip(&world, n, S3, false);
    }
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 3));
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    stage.until_outside("the fetch of the next clip", || {
        yard.log.lock().unwrap().contains(&at(S3, FETCH_VIDEO, 2))
    });
    stage.settle();
    let both = [at(S3, FETCH_VIDEO, 3), at(CLOUD, UPLOAD_NOW, 3), at(S3, FETCH_VIDEO, 2)];
    assert_eq!(yard.asked(), both);
    let held = |stage: &Stage, n| holds(stage.harness.state(), ClipId::from_u128(n));
    assert_eq!([1, 2, 3].map(|n| held(&stage, n)), [false, true, true]);
    press(&mut stage, STOP);
    until_says(&mut stage, STOPPED);
    stage.settle();
    for n in 1..=3 {
        assert_eq!(yard.state(n), (false, vec![S3.to_owned()]), "clip {n}");
    }
    yard.mood().hangs = None;
    yard.asked();

    // The fetch still runs at its clip's turn: that clip waits for it, and no other is asked for.
    yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 3));
    press(&mut stage, GO_ON);
    until_hangs(&mut stage, &yard);
    until_says(&mut stage, "1 of 3 clips");
    stage.settle();
    assert_eq!(yard.asked().last(), Some(&at(CLOUD, REMOVE_FROM_PC, 2)));
    press(&mut stage, STOP);
    until_says(&mut stage, STOPPED);
    stage.settle();
    yard.mood().hangs = None;
    press(&mut stage, GO_ON);
    until_says(&mut stage, MOVED);
    stage.settle();
    for n in 1..=3 {
        assert_eq!(yard.state(n), (false, vec![CLOUD.to_owned()]), "clip {n}");
    }
}

/// The app goes at any step of two clips on their way: both come to their place, and no fetched
/// video stays on this PC.
#[test]
fn two_clips_on_their_way_survive_the_end_of_the_app() {
    for cut in 2..=2 * DELETING.len() {
        let (world, yard) = (world(&format!("moving-two-{cut}")), Yard::new());
        yard.clip(&world, 1, S3, false);
        yard.clip(&world, 2, S3, false);
        yard.mood().cut = Some((cut, true));
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        begin(&mut stage, CLOUD_NAME, true);
        stage.until_outside("the cut", || yard.log.lock().unwrap().len() >= cut);
        let world = stage.into_world();
        *yard.mood() = Mood::default();

        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        until_says(&mut stage, MOVED);
        stage.settle();
        for n in [1, 2] {
            assert_eq!(yard.state(n), (false, vec![CLOUD.to_owned()]), "cut {cut}, clip {n}");
        }
        assert!(has(&stage, "2 of 2 clips"), "cut {cut}");
    }
}

/// A game that runs holds nothing back: the user started the move.
#[test]
fn a_move_goes_on_while_a_game_runs() {
    let (world, yard) = (world("moving-game"), Yard::new());
    yard.clip(&world, 1, S3, false);
    world.recorder.set_status(buffering(), Vec::new());
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    stage.until("the game", |app| {
        app.link.status().is_some_and(|status| status.state.game().is_some())
    });
    begin(&mut stage, CLOUD_NAME, true);
    until_says(&mut stage, MOVED);
    assert_eq!(yard.asked(), DELETING);
}

/// A place that ends under the move: the clip does not fail, the card offers the way out.
#[test]
fn a_place_that_ends_is_waited_for() {
    let (world, yard) = (world("moving-ended"), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 1));
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    until_hangs(&mut stage, &yard);
    dials.of(CLOUD).kill();
    until_says(&mut stage, "Backspin Cloud stopped.");
    yard.mood().hangs = None;
    yard.asked();
    stage.settle();
    assert_eq!(yard.asked(), [""; 0]);
    stage.until("the link to end", |app| {
        app.addons.link(CLOUD).is_some_and(|link| matches!(link.state(), LinkState::Gone(_)))
    });
    let again = "Start again Backspin Cloud";
    let button = stage.harness.query_all_by_role_and_label(Role::Button, again).last();
    button.unwrap().click();
    until_says(&mut stage, MOVED);
    assert_eq!(yard.asked(), DELETING[1..]);
}
