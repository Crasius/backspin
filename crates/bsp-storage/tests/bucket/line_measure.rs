//! The storage's measurement of its line against the local S3 server (`e2e`, The server): it times a
//! real upload, so unlike every other test of the storage this one runs on the real clock. It waits
//! for what the storage tells alone.

use std::sync::Arc;

use backspin_contract::storage::{Found, StorageOp};
use bsp_cloud::CloudCopy;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::target::Target as _;
use bsp_ipc::storage::message::Status;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock as _, QpcClock};
use bsp_storage::pacing::Pacing;
use bsp_storage::testing::in_game;

use crate::net::{Server, changed, copy_is_up};
use crate::rig::{FakeApp, Rig, Serving, checked, recorder as recorder_at};

/// Three parts of 16 MiB.
const BIG: u64 = 48 << 20;

/// What the status says while the line is measured.
const MEASURING: &str = "Measuring the connection.";

fn is_measuring(status: &Status) -> bool {
    status.waits_for.as_deref() == Some(MEASURING)
}

/// The next measurement of the line the page can show that is `wanted`.
fn measured_when(serving: &Serving, wanted: impl Fn(&Found) -> bool) -> Found {
    let state = serving.page(|state| state.speed.found.as_ref().is_some_and(&wanted));
    state.speed.found.expect("it was wanted")
}

/// The line measures itself at setup, again when asked, never during a game, and leaves nothing in
/// the bucket. Prints what it found. It takes about four minutes: the minutes without a game and
/// each test's upload run in real seconds.
#[test]
#[ignore = "measure: the line's own speed test; the local S3 server (BSP_S3_TEST_ENDPOINT) and its bucket"]
fn net_the_line_measures_itself_at_setup_and_again_when_asked_but_never_during_a_game() {
    let server = Server::from_env();
    let rig = Rig::new("measure");
    let prefix = format!("uploader-measure-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    let probe = server.target(&prefix, false).check().expect("the local server answers");
    // Nothing measured, nothing set by hand: a target right after its first passing check.
    let cloud = rig.cloud(server.place(&prefix), Some(checked(probe.stores_crc64nvme)));
    let video = rig.clip("big", 1, usize::try_from(BIG).unwrap(), 60, QpcClock.wall_now());
    let target = server.target(&prefix, false);
    let left = || target.unfinished(Some(bsp_cloud::measure::OBJECT)).expect("the server lists");

    let recorder = recorder_at(&rig, RecorderState::WaitingForGame);
    let uploader = rig.begin_on((Arc::new(QpcClock), Pacing::real()));
    uploader.declare(Some(cloud));
    recorder.is_asked();
    let app = FakeApp::connect(&rig, &uploader);

    // Setup: after the minute without a game the measurement comes first, before the clip.
    app.waits_for(WaitReason::AfterGame.text());
    app.status(is_measuring);
    app.status(|status| !is_measuring(status));
    let first = measured_when(&uploader, |_first| true);
    println!("upload {} bit/s", first.upload);
    assert!(left().is_empty(), "the measurement's upload was aborted");

    // The clip goes up.
    changed(&app, Rig::sidecar(&video).id);
    assert!(CloudCopy::on(&Rig::sidecar(&video), &rig.target).is_some_and(|copy| copy.verified));

    // "Measure again", and a game starts while it runs: it stops in the report's round.
    uploader.ask(StorageOp::Measure).unwrap();
    app.status(is_measuring);
    recorder.says(&in_game());
    let stopped = app.waits_for(WaitReason::Game.text());
    assert!(!is_measuring(&stopped), "{stopped:?}");
    let told = uploader.told();
    assert_eq!(told.last().unwrap().speed.found, Some(first), "the old measurement stands");

    // The game ends: the measurement the user asked for runs after the minute without one.
    recorder.says(&RecorderState::WaitingForGame);
    let third = measured_when(&uploader, |measured| measured.at > first.at);
    println!("tested again: upload {} bit/s", third.upload);
    assert!(left().is_empty(), "nothing of any measurement is left in the bucket");

    copy_is_up(&rig, &target, &video, BIG);
    uploader.ends();
}
