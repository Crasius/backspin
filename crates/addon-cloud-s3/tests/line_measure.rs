//! The add-on's measurement of its line against the local S3 server (`e2e.rs`, The server): it times
//! a real upload, so unlike every other test of the uploader this one runs on the real clock. It
//! waits for the uploader's status messages alone.

#[path = "support/net.rs"]
#[expect(dead_code, reason = "the streams are read by e2e.rs and shipped.rs")]
mod net;
#[expect(dead_code, reason = "the rig and the fakes are shared with the other tests")]
mod support;

use std::sync::Arc;

use addon_cloud_s3::Ended;
use bsp_addon::message::{Status, ToAddon};
use bsp_addon_kit::pacing::Pacing;
use bsp_cloud::CloudCopy;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::LineMeasurement;
use bsp_cloud::target::Target as _;
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, QpcClock};
use bsp_model::units::Bitrate;

use net::{Server, copy_is_up};
use support::{FakeApp, FakeRecorder, Rig, checked, place};

/// Three parts of 16 MiB.
const BIG: u64 = 48 << 20;

fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

/// What the status says while the line is measured.
const MEASURING: &str = "Measuring the connection.";

fn is_measuring(status: &Status) -> bool {
    status.waits_for.as_deref() == Some(MEASURING)
}

/// The rig's measurement of the line at the status `wanted` holds for, which the uploader
/// sends after it saved the measurement.
fn measured_when(
    rig: &Rig,
    app: &FakeApp,
    wanted: impl Fn(&LineMeasurement) -> bool,
) -> LineMeasurement {
    app.status(|_| rig.measured().as_ref().is_some_and(&wanted));
    rig.measured().expect("the measurement the status came after")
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
    let place = place(&server.endpoint, &server.bucket, &prefix);
    // Nothing measured, nothing set by hand: a target right after its first passing check.
    rig.save(&rig.cloud(place, Some(checked(probe.stores_crc64nvme))));
    let clock: Arc<dyn Clock> = Arc::new(QpcClock);
    let video = rig.clip("big", 1, usize::try_from(BIG).unwrap(), 60, clock.wall_now());
    let target = server.target(&prefix, false);
    let left = || target.unfinished(Some(bsp_cloud::measure::OBJECT)).expect("the server lists");

    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let uploader = rig.serve_on(Arc::clone(&clock), Pacing::real());
    recorder.asked();
    let app = FakeApp::connect_now(&rig.addon_pipe);

    // Setup: after the minute without a game the measurement comes first, before the clip.
    app.waits_for(WaitReason::AfterGame.text());
    assert_eq!(rig.measured(), None);
    app.status(is_measuring);
    let done = app.status(|status| !is_measuring(status));
    // The uploader saves a measurement before the round's status goes out.
    let first = rig.measured().expect("the measurement is saved");
    println!("upload {} bit/s", first.upload.as_bps());
    assert!(first.download.is_none(), "no copy to read yet: {done:?}");
    assert!(left().is_empty(), "the measurement's upload was aborted");

    // The clip goes up; with its verified copy the download rate follows by itself.
    let second = measured_when(&rig, &app, |measured| measured.download.is_some());
    println!("download {} bit/s", second.download.unwrap().as_bps());
    assert_eq!((second.at, second.upload), (first.at, first.upload), "the same measurement");
    assert!(CloudCopy::on(&Rig::sidecar(&video), &rig.target).is_some_and(|copy| copy.verified));

    // "Measure again", and a game starts while it runs: it stops in the report's round.
    app.invoke("measure_line", None);
    app.status(is_measuring);
    recorder.set(in_game());
    let stopped = app.waits_for(WaitReason::Game.text());
    assert!(!is_measuring(&stopped), "{stopped:?}");
    assert_eq!(rig.measured(), Some(second), "the old measurement stands");

    // The game ends: the measurement the user asked for runs after the minute without one.
    recorder.set(RecorderState::WaitingForGame);
    let third = measured_when(&rig, &app, |measured| measured.at > second.at);
    println!(
        "tested again: upload {} bit/s, download {:?} bit/s",
        third.upload.as_bps(),
        third.download.map(Bitrate::as_bps)
    );
    assert_eq!(third.download, second.download, "the same line keeps its download rate");
    assert!(left().is_empty(), "nothing of any measurement is left in the bucket");

    copy_is_up(&rig, &target, &video, BIG);
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(), Ended::Stopped);
}
