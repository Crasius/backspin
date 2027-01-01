//! What the app's move of clips needs of an add-on that keeps copies: an honest answer about a copy
//! before another one is deleted, an end to every ask, the recorder's word again after it came
//! back, and hands off the clips on their way. The add-on's real loop answers here.

use std::fs;
use std::path::Path;

use bsp_ipc::storage::message::action::{CHECK_COPY, DELETE_REMOTE, UPLOAD_NOW};
use bsp_ipc::storage::message::status::Activity;
use bsp_ipc::storage::message::{FromStorage, Outcome, ToStorage};
use bsp_model::addon::AddonId;
use bsp_model::stats::RecorderState;
use bsp_storage::recorder::RECONNECT;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::order::{self, Goes, Order};
use bsp_store::library::{self, CopyPatch};
use serde_json::Value;

use super::page::Stand;
use super::rig::{Ask, OWN, Rig, Running, account_id, clip_id, in_game};
use super::service::Holds;
use super::uploads::{first_block, ready};

const GB: u64 = 1_000_000_000;
/// Sends clip 1 by hand and waits until its copy is recorded.
pub fn upload(running: &Running<'_>) {
    let job = running.invoke(UPLOAD_NOW, 1);
    assert_eq!(running.outcome(job), Ok(Outcome::Nothing));
    running.changed(1);
}

fn check(running: &Running<'_>) -> Result<Outcome, String> {
    let job = running.invoke(CHECK_COPY, 1);
    running.outcome(job)
}

/// The check asks the service at that moment: the block cache and the address kept for the stream
/// say nothing. A clip whose object is gone is "not there" and goes up again when it is asked for;
/// no answer is a failure and changes nothing.
#[test]
fn net_a_check_asks_the_service_now_and_a_clip_that_is_gone_goes_up_again() {
    let rig = Rig::by_hand(GB);
    let video = rig.clip(1, 300_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    upload(&running);
    assert_eq!(check(&running), Ok(Outcome::Nothing), "it is there");
    let _played = first_block(&running, 1, 1);

    let held = Rig::copy(&video).expect("recorded");
    let away = ("GET", "/storage/objects/", 503, Value::Null);
    rig.service.set(|state| state.once = vec![away.clone(), away.clone(), away.clone()]);
    assert!(check(&running).is_err(), "the service did not answer");
    assert_eq!(Rig::copy(&video).as_ref(), Some(&held), "nothing is known, nothing changed");
    rig.service.set(|state| state.once.clear());

    rig.service.set(|state| state.objects.remove(&held.object));
    assert_eq!(check(&running), Ok(Outcome::NotThere), "deleted outside Backspin");
    let left = Rig::copy(&video).expect("what it named is not forgotten");
    assert!(!left.verified && left.object == held.object);
    upload(&running);
    let again = Rig::copy(&video).expect("recorded");
    assert!(again.verified && again.object != held.object, "it went up again");
    assert_eq!(check(&running), Ok(Outcome::Nothing));

    running.recorder_says(&in_game());
    assert_eq!(check(&running), Ok(Outcome::Nothing), "a game holds no question");
    running.recorder_says(&RecorderState::WaitingForGame);
    running.ask(&Ask::SignOut);
    running.until(|page| matches!(page.stand, Stand::Out));
    assert!(check(&running).is_err(), "signed out: no answer");
    assert_eq!(Rig::copy(&video), Some(again));
    running.stop();
}

/// Regression (Move clips called it ready, and every clip failed): without a sign-in or a plan that
/// runs no clips can be moved here, and the app reads what to do. Nothing is asked of the service for
/// an account that never was.
#[test]
fn net_without_a_running_plan_no_clips_can_be_moved_here() {
    let says = |running: &Running<'_>, why: &str| {
        running.send(&ToStorage::QueryStatus);
        running.message("what it waits for", |message| match message {
            FromStorage::Status(own) if own.waits_for.as_deref() == Some(why) => Some(own.activity),
            _ => None,
        })
    };
    let rig = Rig::new(GB);
    let _video = rig.clip(1, 1000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    assert_eq!(says(&running, "Sign in to Backspin Cloud to upload."), Activity::Off);
    running.pass(130);
    assert_eq!(rig.service.now().calls, Vec::<String>::new());
    running.stop();

    let rig = Rig::by_hand(GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    rig.service.set(|state| state.plan = Some("Ended"));
    running.ask(&Ask::Opened);
    assert_eq!(says(&running, "Choose a plan to upload."), Activity::Off);
    running.ask(&Ask::SignOut);
    assert_eq!(says(&running, "Sign in to Backspin Cloud to upload."), Activity::Off);
    running.stop();
}

/// The recorded copy of another account says nothing of this one: the clip is not there, whatever
/// the other account holds, and its entry stays for the day the user signs in there again.
#[test]
fn net_a_copy_in_another_account_is_not_there() {
    let rig = Rig::by_hand(GB);
    let video = rig.clip(1, 300_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    upload(&running);
    let own = library::read_entry(&video).expect(OWN);
    let mut other = own.sidecar.copies[0].clone();
    let patch = CopyPatch::Remove { was: other.clone() };
    library::patch_copy(&Catalogue::of(&rig.paths), &own.sidecar_path, own.id, &patch).expect(OWN);
    account_id("someone@example.com").as_str().clone_into(&mut other.target);
    library::patch_copy(
        &Catalogue::of(&rig.paths),
        &own.sidecar_path,
        own.id,
        &CopyPatch::Record(other.clone()),
    )
    .expect(OWN);
    assert_eq!(check(&running), Ok(Outcome::NotThere));
    let entry = library::read_entry(&video).expect(OWN);
    assert_eq!(entry.sidecar.copies, [other]);
    running.stop();
}

/// An ask for a clip whose video left this PC while it waited ends: the clip leaves the slots, so
/// neither its card nor a move waits for it any more.
#[test]
fn net_an_ask_for_a_clip_that_is_not_here_any_more_ends() {
    let rig = Rig::by_hand(GB);
    let video = rig.clip(1, 300_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.send(&ToStorage::Watch { on: true });
    fs::remove_file(&video).expect(OWN);
    let job = running.invoke(UPLOAD_NOW, 1);
    assert_eq!(running.outcome(job), Ok(Outcome::Nothing));
    let clip = clip_id(1).to_string();
    // The slots after the job's end: the round that read the library sends them.
    running.message("the clip leaves the slots", |message| match message {
        FromStorage::Slots(slots) => slots.iter().all(|slot| slot.clip != clip).then_some(()),
        _ => None,
    });
    running.stop();
}

/// The recorder went and came back, as with a restart: the add-on finds it within seconds, idle or
/// paused, so the user's delete is not refused for a game that does not run.
#[test]
fn net_the_recorder_is_found_again_soon_after_it_came_back() {
    let rig = Rig::by_hand(GB);
    let _video = rig.clip(1, 300_000);
    let mut running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    upload(&running);
    for paused in [false, true] {
        if paused {
            running.send(&ToStorage::Pause);
        }
        running.end_recorder();
        running.until(|page| page.is_paused == paused);
        running.looks_within(RECONNECT);
        running.start_recorder(12);
        assert_eq!(check(&running), Ok(Outcome::Nothing), "paused: {paused}");
    }
    running.stop();
}

/// A clip of a move between two places is the move's: it does not go up by its age, and once it
/// was asked for its video stays, though the add-on is set to remove videos after the upload.
#[test]
fn net_a_clip_of_a_move_is_left_to_the_move() {
    let rig = Rig::signed_in(GB);
    rig.rules(|rules| rules.frees_space = true);
    let (moved, other) = (rig.clip(1, 300_000), rig.clip(2, 300_000));
    let list = vec![(clip_id(1), 300_000)];
    let from = AddonId::cloud_s3();
    let order = Order::new(from, Goes::THIS_PC, true, list);
    order::save(&rig.paths.clip_move_file(), Some(&order)).expect(OWN);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.changed(2);
    assert!(!other.exists(), "a clip nobody moves goes up and leaves this PC");
    running.pass(5);
    assert!(Rig::copy(&moved).is_none(), "the moved one is not the add-on's to send");
    upload(&running);
    assert!(Rig::copy(&moved).expect("recorded").verified && moved.exists());
    let job = running.invoke(DELETE_REMOTE, 1);
    assert_eq!(running.outcome(job), Ok(Outcome::Changed));
    running.stop();
}

/// A clip the user brought back to this PC stays there: it does not go up by its age, and an upload
/// that is under way when the mark comes leaves its video. The user's own ask ends the mark, and the
/// add-on's rule holds for the clip again.
#[test]
fn net_a_clip_the_user_brought_back_stays_on_this_pc() {
    let rig = Rig::signed_in(GB);
    rig.rules(|rules| rules.frees_space = true);
    let (back, other) = (rig.clip(1, 300_000), rig.clip(2, 300_000));
    let mark = |video: &Path, clip: u128| {
        library::patch_brought_back(
            &Catalogue::of(&rig.paths),
            &video.with_extension("json"),
            clip_id(clip),
            true,
        )
        .expect(OWN);
    };
    mark(&back, 1);
    // From the start: the upload begins as soon as the line was quiet for long enough, which may be
    // before the page is ready.
    rig.service.set(|state| state.holds = Holds::Completions);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    rig.service.until("the other clip's upload is held", |state| state.held > 0);
    mark(&other, 2);
    rig.service.set(|state| state.holds = Holds::Nothing);
    running.changed(2);
    running.pass(5);
    assert!(Rig::copy(&other).expect("recorded").verified && other.exists(), "marked under way");
    assert!(Rig::copy(&back).is_none() && back.exists(), "not due by its age");

    upload(&running);
    assert!(Rig::copy(&back).expect("recorded").verified && !back.exists(), "the user's ask");
    running.stop();
}
