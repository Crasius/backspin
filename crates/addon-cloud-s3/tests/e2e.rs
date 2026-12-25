//! The end-to-end check of the add-on's uploads and streams (rule `testing`, End to end): the whole
//! process loop against a fake recorder pipe, a fake app and a local S3 server on loopback.
//!
//! # The server
//! `BSP_S3_TEST_ENDPOINT` (`http://127.0.0.1:<port>` or `http://[::1]:<port>` and nothing
//! else) with the test keys in `BSP_S3_TEST_ACCESS_KEY` and `BSP_S3_TEST_SECRET_KEY`, as for
//! `bsp-cloud`'s own check (`bsp-cloud/tests/server`). The bucket (`BSP_S3_TEST_BUCKET`, else
//! `backspin-e2e`) must exist: `bsp-cloud`'s check makes it, so run that one first
//! (`cargo test -p bsp-cloud --test s3_local -- --ignored net`). This crate makes no bucket:
//! the S3 calls are `bsp-cloud`'s, and its check makes it.
//!
//! # Time
//! The gates' waits are a minute without a game and 30 quiet seconds, so the tests run the
//! uploader on a clock they step (`bsp_addon_kit::pacing`): a second per step while the
//! recorder reports, each step waiting for the uploader's rest, over exactly the spans the gates
//! need (`support::open_the_gates`). An upload runs in real time: the test blocks on its message.
//! What the product bounds in time (the stop after a reported game, the pause) is one message and
//! the round right after it, the clock standing still. The measurement of the line is the
//! exception: it times a real upload, so it runs on the real clock (`line_measure.rs`).

#[path = "support/net.rs"]
mod net;
#[path = "support/proxy.rs"]
mod proxy;
#[expect(dead_code, reason = "the rig and the fakes are shared with process.rs")]
mod support;

use addon_cloud_s3::Ended;
use bsp_addon::block::{ANSWER_HEAD, BLOCK_LEN, BlockStatus};
use bsp_addon::message::status::Activity;
use bsp_addon::message::{Status, ToAddon};
use bsp_cloud::files;
use bsp_cloud::gate::WaitReason;
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;

use net::{Server, ask_block, changed, cloud_on, copy_is_up, open_cold};
use proxy::Proxy;
use support::{FakeApp, FakeRecorder, Rig, WALL, open_the_gates, steps, walk};

const MIB: u64 = 1 << 20;
/// Seventeen parts of 16 MiB, one more than the uploads of the process have lanes.
const BIG: u64 = 17 * 16 * MIB;
const SMALL: u64 = MIB;

fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

fn is_uploading(status: &Status) -> bool {
    status.activity == Activity::Working && status.in_flight.is_some()
}

/// Every part of the big clip but its first.
fn later_parts(request: &str) -> bool {
    request.starts_with("PUT ") && request.contains("big") && !is_first_part(request)
}

fn is_first_part(request: &str) -> bool {
    let number = request.split_once("partNumber=").map(|(_, rest)| rest);
    number.is_some_and(|rest| rest.split(['&', ' ']).next() == Some("1"))
}

#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_a_clip_goes_up_after_a_minute_without_a_game_stops_for_one_and_resumes() {
    let server = Server::from_env();
    let proxy = Proxy::to(&server.endpoint, later_parts);
    let via = Server { endpoint: proxy.endpoint.clone(), ..Server::from_env() };
    let rig = Rig::new("e2e");
    let prefix = format!("uploader-e2e-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    rig.save(&cloud_on(&rig, &via, &prefix));
    let steps = steps();
    let big = rig.clip("big", 1, usize::try_from(BIG).unwrap(), 60, WALL);
    let small = rig.clip("small", 2, usize::try_from(SMALL).unwrap(), 40, WALL);
    let big_id = Rig::sidecar(&big).id;

    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);

    // No game for a minute, then 30 quiet seconds, then the clips go up.
    app.waits_for(WaitReason::AfterGame.text());
    let before = proxy.now().opened;
    walk(&steps, &recorder, 58);
    assert_eq!(proxy.now().opened, before, "nothing is dialled within the minute");
    open_the_gates(&steps, &recorder);
    let first = app.status(is_uploading);
    let flight = first.in_flight.unwrap();
    assert_eq!((flight.clip, flight.total), (big_id.to_string(), BIG), "the status names it");

    // The first part is up and in the journal: only then its lane is free for the last one, which
    // the proxy holds as it holds all between. The small clip goes before that one or waits. Then
    // a game starts.
    proxy.until(|counts| counts.held.iter().filter(|line| later_parts(line)).count() == 16);
    let journal = files::journal_file(&rig.paths, big_id);
    assert!(journal.is_file(), "the first part is in the journal");
    // The stop is the report's own round: the clock stands still until it came.
    recorder.set(in_game());
    let stopped = app.waits_for(WaitReason::Game.text());
    assert_eq!((stopped.activity, stopped.in_flight), (Activity::Waiting, None));
    proxy.until(|counts| counts.open == 0);
    let (held, asked) = (std::fs::read(&journal).unwrap(), proxy.now());
    walk(&steps, &recorder, 3);
    assert_eq!(std::fs::read(&journal).unwrap(), held, "nothing went up during the game");
    assert_eq!(proxy.now(), asked, "nothing was asked during the game");
    assert_eq!(Rig::sidecar(&big).copies, [], "no copy yet");

    // The game ends: the upload resumes from its journal. A pause stops it in its message's round,
    // the clock standing still, and a resume finishes it.
    recorder.set(RecorderState::WaitingForGame);
    open_the_gates(&steps, &recorder);
    app.status(is_uploading);
    app.send(&ToAddon::Pause);
    app.status(|status| status.activity == Activity::Paused);
    proxy.let_go();
    app.send(&ToAddon::Resume);
    open_the_gates(&steps, &recorder);
    app.status(|status| {
        status.activity == Activity::Waiting && status.waiting == 0 && status.in_flight.is_none()
    });
    let firsts = proxy.now().passed.iter().filter(|line| is_first_part(line)).count();
    assert_eq!(firsts, 1, "the kept part did not go again");

    // Both clips are up, verified and recorded; the journal is gone, the videos stay.
    let target = server.target(&prefix, false);
    for (video, len) in [(&big, BIG), (&small, SMALL)] {
        copy_is_up(&rig, &target, video, len);
    }
    assert!(!journal.exists(), "the journal went once the copy was recorded");
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(), Ended::Stopped);
}

/// The end of a stream: a clip in the bucket streams on the add-on's data pipes, and the add-on's
/// end fails a read on an open pipe at once instead of leaving it waiting.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_a_streamed_clip_is_served_and_the_add_ons_end_fails_reads() {
    let server = Server::from_env();
    let rig = Rig::new("stream");
    let prefix = format!("addon-stream-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    rig.save(&cloud_on(&rig, &server, &prefix));
    let steps = steps();
    let len = 8 * BLOCK_LEN as u64;
    let video = rig.clip("streamed", 7, usize::try_from(len).unwrap(), 60, WALL);
    let clip = Rig::sidecar(&video).id;
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let addon = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    open_the_gates(&steps, &recorder);
    changed(&app, clip);

    let (now, ahead) = open_cold(&rig, &app, 1, &clip.to_string());
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    for (pipe, block) in [(&ahead, 0), (&now, 7), (&now, 3)] {
        let answer = ask_block(pipe, 1, block, &mut into).expect("the pipe is served");
        assert_eq!(answer.status, BlockStatus::Ok, "block {block}");
    }
    app.send(&ToAddon::Shutdown);
    assert_eq!(addon.ended(), Ended::Stopped);
    let failed = ask_block(&now, 1, 0, &mut into);
    assert!(failed.is_err(), "the pipe is closed: {failed:?}");
    copy_is_up(&rig, &server.target(&prefix, false), &video, len);
}
