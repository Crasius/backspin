//! What the storage does while the recorder reports a game, against a local S3 server (`e2e`, The
//! server).

use std::path::Path;

use bsp_cloud::CloudCopy;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::target::{RemoteRef, Target};
use bsp_ipc::storage::block::{ANSWER_HEAD, BLOCK_LEN, BlockStatus};
use bsp_ipc::storage::message::action::{BRING_BACK, UPLOAD_NOW};
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_storage::pacing::Steps;
use bsp_storage::testing::{Recorder, in_game};

use crate::net::{Server, ask_block, changed, cloud_on, copy_is_up, open_cold};
use crate::proxy::Proxy;
use crate::rig::{FakeApp, Rig, WALL, open_the_gates, recorder as recorder_at, steps, walk};

const MIB: u64 = 1 << 20;

/// "Upload now" on `own` while `recorder` reports a game: the user's clip goes up
/// through `proxy`; after it the storage waits for the game again and, over three seconds of
/// its clock, dials nothing by itself.
fn the_owners_upload_goes(
    (app, steps): (&FakeApp, &Steps),
    recorder: &Recorder,
    proxy: &Proxy,
    own: ClipId,
) {
    let before = proxy.now();
    app.invoke(UPLOAD_NOW, Some(own));
    changed(app, own);
    let now = proxy.now();
    let by_hand = (now.opened - before.opened, now.sent - before.sent);
    assert!(by_hand.0 > 0 && by_hand.1 >= MIB, "the user's upload went through the proxy");
    recorder.report();
    app.waits_for(WaitReason::Game.text());
    let after = proxy.now();
    walk(steps, recorder, 3);
    let later = proxy.now();
    assert_eq!((later.opened, later.sent), (after.opened, after.sent), "the automatic one waits");
}

/// "Move back to this PC" on the clip at `video`, which is up and whose video then leaves this PC,
/// while the recorder reports a game: the video comes back through `proxy` as it was, and the clip
/// is moved: its copy is gone from `target` and from the sidecar.
fn the_owners_bring_back_goes(
    app: &FakeApp,
    (proxy, target): (&Proxy, &dyn Target),
    (rig, video): (&Rig, &Path),
) {
    let own = Rig::sidecar(video).id;
    let copy = CloudCopy::on(&Rig::sidecar(video), &rig.target).expect("the clip is up");
    let was = std::fs::read(video).expect("the video is here");
    std::fs::remove_file(video).expect("the test's own file");
    let before = proxy.now().opened;
    app.invoke(BRING_BACK, Some(own));
    let sentence_of = |message| match message {
        FromStorage::Done { sentence, .. } => Some(sentence.unwrap_or_default()),
        FromStorage::Failed { sentence, .. } => Some(sentence),
        _ => None,
    };
    let moved = "The clip is on this PC again and gone from the cloud storage.";
    assert_eq!(app.message(sentence_of), moved);
    assert!(proxy.now().opened > before, "the user's Bring back went through the proxy");
    assert!(std::fs::read(video).expect("the video is back") == was, "the clip's own bytes");
    assert_eq!(Rig::sidecar(video).copies, [], "moved back: the sidecar names no copy");
    let gone = |object: String| target.stat(&RemoteRef::named(object)).is_err();
    assert!(gone(copy.object.clone()), "moved back: the video is gone from the bucket");
    assert!(gone(copy.sibling("json").expect("a video's name has a sibling")), "its sidecar too");
}

/// The game clause: an automatic upload under way when the
/// recorder reports a game closes its connections before the clock moves at all: the report's own
/// round closes them; then the storage by itself opens no connection and sends no
/// byte while the game is reported. What the user asks for goes: the clip of "Upload now" goes up
/// and is verified while the automatic one behind it still waits, the stream the app opens is
/// served, and "Bring back to this PC" brings that clip's video back.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_while_a_game_is_reported_only_the_owners_upload_and_stream_dial() {
    let server = Server::from_env();
    // The big clip's parts are held: it is still going up when the game starts.
    let big_parts = |request: &str| request.starts_with("PUT ") && request.contains("big");
    let proxy = Proxy::to(&server.endpoint, big_parts);
    let via = Server { endpoint: proxy.endpoint.clone(), ..Server::from_env() };
    let rig = Rig::new("gamegate");
    let prefix = format!("addon-gamegate-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    let cloud = cloud_on(&rig, &via, &prefix);
    let small = rig.clip("small", 1, usize::try_from(MIB).unwrap(), 60, WALL);
    let big = rig.clip("big", 2, usize::try_from(48 * MIB).unwrap(), 40, WALL);
    let own = rig.clip("own", 3, usize::try_from(MIB).unwrap(), 1, WALL);
    let small_id = Rig::sidecar(&small).id;
    let recorder = recorder_at(&rig, RecorderState::WaitingForGame);
    let steps = &steps();
    let serving = rig.serve(steps, &cloud);
    let app = FakeApp::connect(&rig, &serving);
    recorder.heard(steps);
    open_the_gates(steps, &recorder);
    changed(&app, small_id);
    proxy.until(|counts| !counts.held.is_empty());
    assert!(proxy.now().open > 0, "the upload is under way through the proxy");

    // The report's own round closes every connection: the clock stands still meanwhile.
    recorder.says(&in_game());
    proxy.until(|counts| counts.open == 0);
    app.waits_for(WaitReason::Game.text());
    let held = proxy.now();
    walk(steps, &recorder, 10);
    assert_eq!(proxy.now(), held, "no connection and no byte while the game is reported");

    let own_id = Rig::sidecar(&own).id;
    the_owners_upload_goes((&app, steps), &recorder, &proxy, own_id);
    assert_eq!(Rig::sidecar(&big).copies, [], "the big clip, due by its age, is not up");

    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let (now, _ahead) = open_cold(&rig, &app, 1, &small_id.to_string());
    let answer = ask_block(&now, 1, 0, &mut into).expect("the storage serves the pipe");
    assert_eq!(answer.status, BlockStatus::Ok, "the stream the app opened is served");
    let len = usize::try_from(answer.len).unwrap();
    let local = std::fs::read(&small).expect("the video stays");
    assert_eq!(&into[ANSWER_HEAD..ANSWER_HEAD + len], &local[..len], "the clip's own bytes");
    app.send(&ToStorage::CloseStream { stream: 1 });

    let target = server.target(&prefix, false);
    the_owners_bring_back_goes(&app, (&proxy, &target), (&rig, &own));
    recorder.report();

    serving.ends();
    copy_is_up(&rig, &target, &small, MIB);
}
