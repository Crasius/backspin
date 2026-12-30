//! Moves that something disturbs: a copy that is recorded and not there, a place that does not
//! answer, one that is switched off, the user's own rename and delete, a file that does not read.

use std::sync::Arc;

use bsp_ipc::storage::message::FromStorage;
use bsp_ipc::storage::message::action::{
    CHECK_COPY, DELETE_REMOTE, FETCH_VIDEO, REMOVE_FROM_PC, UPLOAD_NOW,
};
use bsp_ipc::storage::message::status::{Activity, Status};
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;

use super::DELETING;
use super::yard::*;
use crate::app::addons::Standing;
use crate::app::addons::moving::holds;
use crate::app::addons::moving::writes::MOVING;
use crate::app::nav::Page;
use crate::app::walkthrough::Stage;

fn switch(stage: &mut Stage, place: &str, on: bool) {
    let app = stage.harness.state_mut();
    let mut storages = app.addons.storages().to_vec();
    let own = storages.iter_mut().find(|own| own.id.as_str() == place).unwrap();
    own.standing = if on { Standing::On } else { Standing::Off };
    app.follow_storages(storages);
}

/// Regression: the clip's files name a copy in the second place that is not there (its folder,
/// bucket or account is another one since, or the object was deleted), and the video is on this PC.
/// The copy in the first place went on that entry's word. Now the place is asked, and the clip goes
/// up again, also when the first place keeps its copy.
#[test]
fn a_copy_that_is_only_recorded_is_made_before_the_other_one_goes() {
    for (name, is_here, deletes) in
        [("here", true, true), ("kept", true, false), ("away", false, true)]
    {
        let (world, yard) = (world(&format!("moving-stale-{name}")), Yard::new());
        yard.clip(&world, 1, S3, is_here);
        yard.record(&yard.entry(1), CLOUD, true);
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        choose(&mut stage, CLOUD_NAME, deletes);
        assert!(has(&stage, "1 clip is there already. Backspin checks that"));
        stage.audit("the window of a move with recorded copies");
        let (label, _) = main_button(&stage).unwrap();
        press(&mut stage, &label);
        if deletes {
            press(&mut stage, "Move and delete");
        }
        until_says(&mut stage, if deletes { MOVED } else { COPIED });
        stage.settle();
        let mut steps = vec![at(CLOUD, CHECK_COPY, 1), at(CLOUD, UPLOAD_NOW, 1)];
        if !is_here {
            steps.insert(1, at(S3, FETCH_VIDEO, 1));
        }
        if deletes {
            steps.extend([at(CLOUD, CHECK_COPY, 1), at(S3, DELETE_REMOTE, 1)]);
        }
        if !is_here {
            steps.push(at(CLOUD, REMOVE_FROM_PC, 1));
        }
        assert_eq!(yard.asked(), steps, "{name}");
        assert!(yard.has(CLOUD, 1) && yard.has(S3, 1) != deletes, "{name}");
        assert_eq!(yard.state(1).0, is_here, "{name}");
    }
}

/// Regression: a clip that is only on its copies was trimmed at one of the places, so the cut is there and
/// the whole clip at the other. A move took one of the two away. Now neither place is asked for anything,
/// whichever way the clip goes and whether the copies are to stay, and the card says why.
#[test]
fn two_versions_of_a_clip_stay_at_both_places() {
    for (name, whole_at, cut_at) in [("cut-there", S3, CLOUD), ("cut-here", CLOUD, S3)] {
        for deletes in [false, true] {
            let (world, yard) = (world(&format!("moving-versions-{name}-{deletes}")), Yard::new());
            yard.clip(&world, 1, whole_at, false);
            let mut cut = yard.entry(1);
            cut.size = ByteSize::from_bytes(cut.size.as_bytes() / 2);
            cut.modified = cut.modified + TimeSpan::from_secs(60);
            yard.record(&cut, cut_at, true);
            yard.there.lock().unwrap().insert((cut_at.to_owned(), 1));
            let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
            begin(&mut stage, CLOUD_NAME, deletes);
            until_says(&mut stage, "have two different versions of it, so both stay.");
            assert_eq!(yard.asked(), Vec::<String>::new(), "{name}, deletes: {deletes}");
            assert!(yard.has(S3, 1) && yard.has(CLOUD, 1), "{name}, deletes: {deletes}");
            assert_eq!(yard.state(1).1.len(), 2, "{name}, deletes: {deletes}");
        }
    }
}

/// A clip both places hold: the second place is asked, and nothing is copied. No answer is not "not
/// there": nothing is deleted, nothing goes up again, the card says why, and the move asks again.
#[test]
fn a_place_that_gives_no_answer_is_waited_for() {
    let (world, yard) = (world("moving-silent"), Yard::new());
    yard.clip(&world, 1, S3, true);
    yard.record(&yard.entry(1), CLOUD, true);
    yard.there.lock().unwrap().insert((CLOUD.to_owned(), 1));
    yard.mood().fails.insert(at(CLOUD, CHECK_COPY, 1), "You are offline.");
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    let silent = "Backspin Cloud did not say whether it has the clip, so Backspin waits. You are";
    until_says(&mut stage, silent);
    stage.audit("a move that waits for an answer");
    stage.until_outside("it asks again", || yard.log.lock().unwrap().len() >= 3);
    assert!(yard.asked().iter().all(|asked| *asked == at(CLOUD, CHECK_COPY, 1)));
    // Stop does not wait for the answer.
    until_says(&mut stage, silent);
    press(&mut stage, STOP);
    until_says(&mut stage, STOPPED);
    assert_eq!(yard.state(1).1.len(), 2, "both copies are there");
    yard.asked();
    yard.mood().fails.clear();
    press(&mut stage, GO_ON);
    until_says(&mut stage, MOVED);
    stage.settle();
    assert_eq!(yard.asked(), [at(CLOUD, CHECK_COPY, 1), at(S3, DELETE_REMOTE, 1)]);
}

/// Regression: a place switched off while its job ran never ended the job for the move, which hung,
/// also on Stop, until the app started again.
#[test]
fn a_place_switched_off_during_its_job_does_not_hang_the_move() {
    let (world, yard) = (world("moving-off"), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(S3, FETCH_VIDEO, 1));
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    until_hangs(&mut stage, &yard);
    switch(&mut stage, S3, false);
    until_says(&mut stage, "Private Cloud is switched off. Switch it on to go on.");
    yard.asked();
    yard.mood().hangs = None;
    switch(&mut stage, S3, true);
    until_says(&mut stage, MOVED);
    assert_eq!(yard.asked(), DELETING);
}

/// The user's own rename and delete leave the clip on its way alone, in the library as in the
/// editor and through the delete of its copy; the other clips are theirs as before.
#[test]
fn the_clip_on_its_way_is_not_renamed_or_deleted() {
    let (world, yard) = (world("moving-writes"), Yard::new());
    yard.clip(&world, 1, S3, true);
    yard.clip(&world, 2, S3, true);
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 2));
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, false);
    until_hangs(&mut stage, &yard);
    stage.settle();
    assert!(holds(stage.harness.state(), ClipId::from_u128(2)));
    let writes = Arc::clone(&stage.harness.state().sources.writes);
    let (free, held) = (yard.entry(1), yard.entry(2));
    let refused = writes.rename(&held, "Another name").unwrap_err();
    assert_eq!(refused.to_string(), MOVING.get());
    writes.rename(&free, "Another name").unwrap();
    // The library's own way: its delete says why the clip stays.
    stage.harness.state_mut().library.delete_here(Arc::new(held.clone()));
    stage.open(Page::Library);
    until_says(&mut stage, MOVING.get());
    assert!(held.video_path.exists() && held.sidecar_path.exists());
}

/// Regression: a clip whose video was here before the move kept the mark that it left the first
/// place after its delete failed or the user stopped, so that place never took a later cut of it.
#[test]
fn a_clip_that_did_not_leave_is_the_first_places_again() {
    for stops in [false, true] {
        let world = world(&format!("moving-mark-{stops}"));
        let yard = Yard::new();
        yard.clip(&world, 1, S3, true);
        yard.mood().fails.insert(at(S3, DELETE_REMOTE, 1), "The key may not delete.");
        let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
        begin(&mut stage, CLOUD_NAME, true);
        stage.until_outside("the delete", || {
            yard.log.lock().unwrap().contains(&at(S3, DELETE_REMOTE, 1))
        });
        if stops {
            press(&mut stage, STOP);
            until_says(&mut stage, STOPPED);
        } else {
            until_says(&mut stage, "\u{201c}Round 1\u{201d}: The key may not delete.");
        }
        assert_eq!(moved_from(&yard, 1), [""; 0], "stops: {stops}");
        assert_eq!(yard.state(1).1.len(), 2);
    }
}

/// Regression: a stop needed both places. With the second one gone, the first one alone lets the
/// fetched video go.
#[test]
fn a_stop_needs_only_the_place_that_lets_the_video_go() {
    let (world, yard) = (world("moving-stop-gone"), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 1));
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    until_hangs(&mut stage, &yard);
    dials.of(CLOUD).kill();
    until_says(&mut stage, "Backspin Cloud stopped.");
    press(&mut stage, STOP);
    until_says(&mut stage, STOPPED);
    assert_eq!(yard.state(1), (false, vec![S3.to_owned()]));
    assert_eq!(yard.asked().last(), Some(&at(S3, REMOVE_FROM_PC, 1)));
}

/// The place that would let the fetched video go is gone as well: the card names the video that
/// stays before "Close" forgets it.
#[test]
fn a_video_that_stays_on_this_pc_is_named() {
    let (world, yard) = (world("moving-left"), Yard::new());
    yard.clip(&world, 1, S3, false);
    yard.mood().hangs = Some(at(CLOUD, UPLOAD_NOW, 1));
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
    begin(&mut stage, CLOUD_NAME, true);
    until_hangs(&mut stage, &yard);
    dials.of(S3).kill();
    press(&mut stage, STOP);
    until_says(&mut stage, "Fetched on the way and still on this PC: \u{201c}Round 1\u{201d}.");
    assert!(has(&stage, "Its video stays on this PC. Private Cloud stopped."));
    stage.audit("a move that left a video");
    assert!(yard.state(1).0);
}

/// Regression: a file that does not read ended the move without a word to the user.
#[test]
fn a_move_that_does_not_read_is_told() {
    let (world, yard) = (world("moving-unread"), Yard::new());
    yard.clip(&world, 1, S3, false);
    std::fs::create_dir_all(world.scratch.paths().local_dir()).unwrap();
    std::fs::write(world.scratch.paths().clip_move_file(), "{").unwrap();
    let (mut stage, _) = start(world, &yard, &[S3, CLOUD]);
    until_says(&mut stage, "Backspin could not read how far your clips were");
    assert_eq!(yard.asked(), [""; 0]);
    stage.audit("the page after a move that does not read");
}

/// Regression: a first place that may not delete said so only after whole copies of three clips.
#[test]
fn a_place_that_may_not_delete_takes_no_move_that_deletes() {
    let (world, yard) = (world("moving-no-right"), Yard::new());
    yard.clip(&world, 1, S3, false);
    let (mut stage, dials) = start(world, &yard, &[S3, CLOUD]);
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
