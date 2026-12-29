//! What a clip's menu offers of its copy in a bucket.

use std::path::Path;

use backspin_contract::storage::Storage as Said;
use bsp_ipc::storage::message::action::{
    Action, BRING_BACK, DELETE_REMOTE, REMOVE_FROM_PC, STOP_UPLOAD, UPLOAD_NOW,
};
use bsp_ipc::storage::message::slot::Phase;
use bsp_ipc::storage::message::{ClipOffer, FromStorage, ToStorage};
use bsp_model::ids::ClipId;

use crate::process::{slot_of, with_copy};
use crate::rig::{FakeApp, Rig, Untouched, WALL, checked, place, steps};

/// The rig's target as the user named it; `tested` gives it a passed connection test.
fn cloud(rig: &Rig, target: &Untouched, tested: bool) -> Said {
    rig.store_keys("test-access", "test-secret-0001");
    let check = tested.then(|| checked(false));
    let said = rig.cloud(place(&target.endpoint, "backspin", ""), check);
    Said { name: "Backblaze B2".to_owned(), ..said }
}

fn offers(app: &FakeApp, clips: &[String]) -> Vec<ClipOffer> {
    app.send(&ToStorage::ClipActions { ask: 7, clips: clips.to_vec(), video: None });
    app.message(|message| match message {
        FromStorage::Actions { ask: 7, offers } => Some(offers),
        _ => None,
    })
}

/// What the menu of `clip` alone offers.
fn menu(app: &FakeApp, clip: ClipId) -> Vec<Action> {
    let mut offers = offers(app, &[clip.to_string()]);
    assert_eq!(offers.len(), 1, "one offer for the one clip asked");
    offers.remove(0).actions
}

fn entries(app: &FakeApp, clip: ClipId) -> Vec<(String, String)> {
    menu(app, clip).into_iter().map(|action| (action.id, action.label)).collect()
}

fn ids(offer: ClipOffer) -> (String, Vec<String>) {
    (offer.clip, offer.actions.into_iter().map(|action| action.id).collect())
}

fn gone(video: &Path) {
    std::fs::remove_file(video).expect("the test's own file");
}

/// One ask answers every clip it names, in the order named: a clip only on its copy offers Bring
/// back and the delete there, and a clip that is not in the library or no clip at all gets an empty
/// offer, so the app knows the ask is answered.
#[test]
fn one_ask_answers_every_clip_it_names_in_order() {
    let rig = Rig::new("menu-batch");
    let target = Untouched::listen();
    let video = rig.clip("away", 1, 4096, 1, WALL);
    let steps = steps();
    let clip = with_copy(&rig, &video, &*steps).to_string();
    gone(&video);
    let serving = rig.serve(&steps, &cloud(&rig, &target, true));
    let app = FakeApp::connect(&rig, &serving);
    let missing = ClipId::from_u128(0xdead).to_string();
    let asked = offers(&app, &[missing.clone(), clip.clone(), "x".to_owned()]);
    let asked: Vec<_> = asked.into_iter().map(ids).collect();
    let back = vec![BRING_BACK.to_owned(), DELETE_REMOTE.to_owned()];
    assert_eq!(asked, [(missing, Vec::new()), (clip, back), ("x".to_owned(), Vec::new())]);
}

/// The user's manual upload: a clip here without a copy offers "Upload to" the target, by name and
/// bucket, once its test passed; the clip in flight offers "Stop upload" instead; a clip already up
/// in the bucket offers no upload.
#[test]
fn the_menu_offers_the_upload_to_the_tested_target_until_the_clip_is_up() {
    let target = Untouched::listen();
    let rig = Rig::new("menu-untested");
    let clip = Rig::sidecar(&rig.clip("here", 1, 4096, 1, WALL)).id;
    let untested = rig.serve(&steps(), &cloud(&rig, &target, false));
    let app = FakeApp::connect(&rig, &untested);
    assert_eq!(entries(&app, clip), [], "nothing before the connection test passed");

    let rig = Rig::new("menu-upload");
    let clip = Rig::sidecar(&rig.clip("here", 1, 4096, 1, WALL)).id;
    let other = Rig::sidecar(&rig.clip("other", 2, 4096, 1, WALL)).id;
    let steps = steps();
    let up = with_copy(&rig, &rig.clip("up", 3, 4096, 1, WALL), &*steps);
    let serving = rig.serve(&steps, &cloud(&rig, &target, true));
    let app = FakeApp::connect(&rig, &serving);
    let upload = (UPLOAD_NOW.to_owned(), "Upload to Backblaze B2 (backspin)".to_owned());
    assert_eq!(entries(&app, clip), [upload]);
    // One of several clips in flight: each of them offers its own stop.
    app.send(&ToStorage::Watch { on: true });
    for clip in [other, clip] {
        app.invoke(UPLOAD_NOW, Some(clip));
        slot_of(&app, clip, |slot| slot.phase == Some(Phase::Going));
    }
    assert_eq!(entries(&app, clip), [(STOP_UPLOAD.to_owned(), "Stop upload".to_owned())]);

    let ids: Vec<String> = entries(&app, up).into_iter().map(|(id, _)| id).collect();
    assert_eq!(ids, [REMOVE_FROM_PC, DELETE_REMOTE], "up in the bucket: no upload entry");
}

/// Without a word of the recorder no copy action of a clip's menu is held back, whether its video
/// is here or away.
#[test]
fn every_copy_action_is_offered_whatever_the_recorder_says() {
    let rig = Rig::new("game-copy");
    let target = Untouched::listen();
    let video = rig.clip("here", 1, 4096, 1, WALL);
    let steps = steps();
    let clip = with_copy(&rig, &video, &*steps);
    let serving = rig.serve(&steps, &cloud(&rig, &target, true));
    let app = FakeApp::connect(&rig, &serving);
    let is_free = || {
        let menu = menu(&app, clip);
        !menu.is_empty() && menu.iter().all(|action| action.disabled.is_none())
    };
    assert!(is_free(), "the video is here");
    gone(&video);
    assert!(is_free(), "the video is away");
}
