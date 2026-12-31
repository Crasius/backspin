//! The space and the plan: full, held by uploads that never finished, no plan, an ended plan.

use std::cell::Cell;
use std::collections::BTreeMap;

use bsp_ipc::storage::message::action::{DELETE_REMOTE, STOP_UPLOAD};
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::stats::RecorderState;

use super::page::{Room, Stand, State};
use super::rig::{Ask, Rig, Running};
use super::service::{Object, Upload, problem};
use super::uploads::ready;

const MB: u64 = 1_000_000;

fn ended(size: u64) -> Upload {
    let parts = BTreeMap::new();
    Upload { name: "old".to_owned(), size, part_size: 5_242_880, parts, is_ended: true }
}

fn id(at: u32) -> String {
    format!("99999999-0000-7000-8000-{at:012}")
}

fn room(stand: &Stand) -> Option<Room> {
    if let Stand::Running { room, .. } = stand { Some(*room) } else { None }
}

/// Whether the plan is full by what the app was told last; `None` without a plan.
fn is_full(running: &Running<'_>) -> Option<bool> {
    // The page may show a plan the storage has not heard of yet.
    running.rests();
    running.send(&ToStorage::QueryStatus);
    // The control thread answers in turn.
    let last = running.invoke(STOP_UPLOAD, 99);
    let said = Cell::new(None);
    running.message("the status", |message| {
        if let FromStorage::Status(status) = message {
            said.set(status.space.map(|space| space.full));
        }
        matches!(message, FromStorage::Done { job, .. } if *job == last).then_some(())
    });
    said.get()
}

/// A clip that does not fit stops the uploads and says so; once the user made room, the next look
/// at the space lets them go on.
#[test]
fn net_a_full_storage_stops_the_uploads_until_there_is_room() {
    let rig = Rig::signed_in(3 * MB);
    let video = rig.clip(1, 2_000_000);
    let etag = "\"0\"".to_owned();
    let object = Object { name: "other".to_owned(), bytes: vec![0; 2_000_000], etag };
    rig.service.set(|state| state.objects.insert(id(1), object));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    // The refusal is known before the upload it ends is over.
    let page = running
        .until(|page| room(&page.stand) == Some(Room::Full) && page.overview.going.is_empty());
    assert!(matches!(page.overview.state, State::Stopped(_)), "{:?}", page.overview.state);
    assert_eq!(is_full(&running), Some(true));
    assert_eq!(rig.service.calls("POST /api/v1/storage/uploads"), 2, "asked once more, then not");
    running.pass(30);
    assert_eq!(rig.service.calls("POST /api/v1/storage/uploads"), 2);

    rig.service.set(|state| state.objects.clear());
    running.ask(&Ask::Opened);
    running.pass(1);
    running.until(|page| room(&page.stand) == Some(Room::Fits));
    running.quiet_the_line();
    running.changed(1);
    assert!(Rig::copy(&video).is_some_and(|copy| copy.verified));
    running.until(|page| room(&page.stand) == Some(Room::Fits));
    running.stop();
}

/// Uploads whose time ran out are cleared at the start and give their space back; one the store
/// does not let go of holds it, and the user is not told to buy more.
#[test]
fn net_ended_uploads_are_cleared_and_what_stays_holds_the_space() {
    let rig = Rig::signed_in(3 * MB);
    rig.service.set(|state| {
        state.uploads.insert(id(1), ended(2 * MB));
        state.uploads.insert(id(2), Upload { is_ended: false, ..ended(MB / 2) });
    });
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    rig.service.until("the ended upload is cleared", |state| state.uploads.len() == 1);
    assert!(rig.service.now().uploads.contains_key(&id(2)), "one that runs is not touched");

    rig.service.set(|state| {
        state.uploads.insert(id(3), ended(2 * MB));
        let refused = ("DELETE", "/uploads/", 502, problem("store-refused"));
        state.once.push(refused);
    });
    let _video = rig.clip(1, 2_000_000);
    // The library is read again within 300 s, and the line has to be quiet from then on.
    running.pass(335);
    running.until(|page| room(&page.stand) == Some(Room::Held));
    assert_eq!(is_full(&running), Some(false));
    running.stop();
}

/// Without a plan nothing goes up. When a plan ended, the clips stay until the service deleted
/// them; then the copies go from the sidecars, those of this account and only those.
#[test]
fn net_an_ended_plan_keeps_the_copies_until_the_clips_are_deleted() {
    let rig = Rig::signed_in(250 * MB);
    let video = rig.clip(1, 300_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.changed(1);

    rig.service.set(|state| {
        state.plan = Some("Ended");
        state.deletion_at = Some("2099-01-18T12:00:00+00:00".to_owned());
    });
    running.ask(&Ask::Opened);
    running.pass(1);
    let page = running.until(|page| matches!(page.stand, Stand::Ended { .. }));
    assert!(matches!(page.stand, Stand::Ended { until: Some(()), is_due: false }));
    assert_eq!(is_full(&running), None);
    // The storage has heard of the end by now. A clip from before that may begin to go up, and the
    // service refuses it.
    let _second = rig.clip(2, 300_000);
    let started = rig.service.calls("POST /api/v1/storage/uploads");
    running.pass(400);
    assert_eq!(rig.service.calls("POST /api/v1/storage/uploads"), started, "nothing goes up");
    assert!(Rig::copy(&video).is_some(), "the copy stays while the clip does");

    // A failed list decides nothing.
    rig.service.set(|state| {
        state.deletion_at = None;
        state.objects.clear();
        let refused = ("GET", "/storage/objects", 502, problem("store-refused"));
        state.once.push(refused);
    });
    running.ask(&Ask::Opened);
    running.pass(1);
    running.until(|page| matches!(page.stand, Stand::Ended { until: None, .. }));
    running.pass(1);
    rig.service.until("the list is refused", |state| state.once.is_empty());
    assert!(Rig::copy(&video).is_some(), "a call that failed takes no copy");
    running.pass(901);
    running.until(|page| page.trouble.is_none());
    running.pass(1);
    running.changed(1);
    assert!(Rig::copy(&video).is_none(), "the clip is gone and so is its copy");
    running.stop();
}

/// The user deletes a clip in the cloud: the clip and what lies beside it go, and the page shows
/// the space that came back.
#[test]
fn net_a_deleted_clip_gives_its_space_back() {
    let rig = Rig::signed_in(250 * MB);
    let video = rig.clip(1, 300_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.changed(1);
    assert_eq!(rig.service.now().objects.len(), 3, "the video, its picture, its sidecar");
    let used = |stand: &Stand| {
        if let Stand::Running { used, .. } = stand { *used } else { u64::MAX }
    };
    // The add-on reads the space while the files go up, and then again 5 s later: as long as the
    // clock stands, it does not know of the last one.
    running.pass(5);
    running.until(|page| used(&page.stand) > 300_000);
    let done = running.done(running.invoke(DELETE_REMOTE, 1));
    assert_eq!(done, Ok(Some("The clip was deleted in Backspin Cloud.".to_owned())));
    assert!(rig.service.now().objects.is_empty() && Rig::copy(&video).is_none());
    // The space was read a moment ago for the upload.
    running.pass(5);
    running.until(|page| used(&page.stand) == 0);
    running.stop();
}
