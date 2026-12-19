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
//! recorder reports, each step waiting for the uploader's rest (`support::walk_until`), until
//! the status or the message the test waits for came; the clock seconds it may take are the
//! hang guard. What the product bounds in time (the stop after a reported game, the pause, the
//! reload) is one message and the round right after it: the test waits for it with the clock
//! standing still, so it took no time of the product's, and prints the real time it took. The
//! measurement of the line is the exception: it times a real upload, so its test runs on the
//! real clock and waits for the uploader's status messages alone.
//!
//! # Numbers
//! The tests print what they measured (`--nocapture`): the stop time, and the test process's
//! CPU time and working set while the uploader uploads and while the line is measured. The
//! process also holds the fake recorder, the fake app, the test's own threads and every other
//! test that runs beside it: alone (`--exact`) the numbers are an upper bound for the uploader;
//! beside the other tests they are not (a run read 361 ms CPU per second "during a game" from a
//! process whose other tests wrote and streamed a 256 MiB clip). The add-on's
//! own CPU while it waits is measured on its program as a child process (`shipped.rs`).

#[path = "support/net.rs"]
mod net;
#[expect(dead_code, reason = "the rig and the fakes are shared with process.rs")]
mod support;

use std::fs::File;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use addon_cloud_s3::Ended;
use bsp_addon::block::{ANSWER_HEAD, BLOCK_LEN, BlockRequest, BlockStatus};
use bsp_addon::message::status::Activity;
use bsp_addon::message::{FromAddon, Status, ToAddon};
use bsp_addon_kit::pacing::Pacing;
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::LineMeasurement;
use bsp_cloud::target::Target as _;
use bsp_cloud::{CloudCopy, files};
use bsp_ipc::data;
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::Bitrate;
use bsp_testkit::Watchdog;

use net::{Server, ask_block, cloud_on, copy_is_up, open_cold};
use support::{
    FakeApp, FakeRecorder, Rig, Stopwatch, Untouched, checked, place, steps, walk, walk_until,
};

const MIB: u64 = 1 << 20;
/// Three parts of 16 MiB.
const BIG: u64 = 48 * MIB;
const SMALL: u64 = MIB;
/// The hang guard of a wait for one message.
const SOON: TimeSpan = TimeSpan::from_secs(30);
/// The hang guard of a walk, in clock seconds: the minute after a game, the quiet line and an
/// upload of [`BIG`] at 8 Mbit/s fit many times.
const MOST: u32 = 900;

fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

/// The test process's CPU time and working set now (`net::usage`).
fn usage() -> (TimeSpan, u64) {
    net::usage(std::process::id())
}

/// What the test process used between `before` and now, over `real`: CPU milliseconds per
/// second and the working set in MiB, as text.
#[expect(clippy::cast_precision_loss, reason = "milliseconds and bytes for a printed number")]
fn used(before: (TimeSpan, u64), real: TimeSpan) -> String {
    let after = usage();
    let cpu = (after.0 - before.0).as_hns() as f64 / 10_000.0 / real.as_secs_f64();
    format!(
        "{cpu:.2} ms CPU per second over {real}, working set {:.1} MiB",
        after.1 as f64 / MIB as f64
    )
}

fn is_uploading(status: &Status) -> bool {
    status.activity == Activity::Working && status.in_flight.is_some()
}

/// What the status says while the line is measured.
const MEASURING: &str = "Measuring the connection.";

fn is_measuring(status: &Status) -> bool {
    status.waits_for.as_deref() == Some(MEASURING)
}

/// The first status come so far that `wanted` holds for, past every other message.
fn seen(app: &FakeApp, wanted: impl Fn(&Status) -> bool) -> Option<Status> {
    app.pending(|message| match message {
        FromAddon::Status(status) => wanted(&status).then_some(status),
        _ => None,
    })
}

/// The rig's measurement of the line at the status `wanted` holds for, which the uploader
/// sends after it saved the measurement; fails the test after `within`, a hang guard.
fn measured_when(
    rig: &Rig,
    app: &FakeApp,
    within: TimeSpan,
    wanted: impl Fn(&LineMeasurement) -> bool,
) -> LineMeasurement {
    app.status(within, |_| rig.measured().as_ref().is_some_and(&wanted));
    rig.measured().expect("the measurement the status came after")
}

#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_a_clip_goes_up_after_a_minute_without_a_game_stops_for_one_and_resumes() {
    let _watchdog = Watchdog::new("uploader e2e", Duration::from_mins(25));
    let server = Server::from_env();
    let rig = Rig::new("e2e");
    let prefix = format!("uploader-e2e-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    // 8 Mbit/s of the clock: a megabyte a step, so the game starts in the second part.
    rig.save(&cloud_on(&rig, &server, &prefix, Some(Bitrate::from_mbps(8))));
    let steps = steps();
    let big = rig.clip("big", 1, usize::try_from(BIG).unwrap(), 60, steps.wall_now());
    let small = rig.clip("small", 2, usize::try_from(SMALL).unwrap(), 40, steps.wall_now());
    let big_id = Rig::sidecar(&big).id;

    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);

    // No game for a minute, then 30 quiet seconds, then the oldest clip goes up.
    let began = steps.now();
    app.waits_for(SOON, WaitReason::AfterGame.text());
    let line = walk_until(&steps, &recorder, MOST, || {
        seen(&app, |status| status.waits_for.as_deref() == Some(WaitReason::LineMeasuring.text()))
    });
    line.expect("the minute without a game passes");
    let waited = steps.now().since(began);
    assert!(waited >= TimeSpan::from_secs(60), "the game gate opened after {waited}");
    let first = walk_until(&steps, &recorder, MOST, || seen(&app, is_uploading));
    let first = first.expect("the quiet line opens");
    let flight = first.in_flight.unwrap();
    assert_eq!((flight.clip, flight.total), (big_id.to_string(), BIG), "the status names it");
    assert_eq!(first.waiting, 1, "the small clip waits behind it");

    // A part is up and in the journal; then a game starts.
    let (before, measured) = (usage(), Stopwatch::start());
    let part = walk_until(&steps, &recorder, MOST, || {
        seen(&app, |status| status.in_flight.as_ref().is_some_and(|flight| flight.done >= 20 * MIB))
    });
    part.expect("the first part goes up");
    println!("uploading: {}", used(before, measured.elapsed()));
    let journal = files::journal_file(&rig.paths, big_id);
    assert!(journal.is_file(), "the first part is in the journal");
    // The stop is the report's own round: the clock stands still until it came.
    let reported = Stopwatch::start();
    recorder.set(in_game());
    let stopped = app.waits_for(SOON, WaitReason::Game.text());
    println!("stop after a reported game: {} ms", reported.elapsed().as_millis());
    assert_eq!((stopped.activity, stopped.in_flight), (Activity::Waiting, None));
    let held = std::fs::read(&journal).unwrap();
    walk(&steps, &recorder, 3);
    assert_eq!(std::fs::read(&journal).unwrap(), held, "nothing went up during the game");
    assert_eq!(Rig::sidecar(&big).copies, [], "no copy yet");

    // The game ends: the upload resumes from its journal.
    recorder.set(RecorderState::WaitingForGame);
    let resumed = walk_until(&steps, &recorder, MOST, || {
        seen(&app, |status| {
            is_uploading(status) && status.in_flight.as_ref().is_some_and(|flight| flight.done > 0)
        })
    });
    let flight = resumed.expect("the minute after the game passes").in_flight.unwrap();
    assert_eq!(flight.clip, big_id.to_string());
    assert!(flight.done >= 16 * MIB, "it begins after the kept part: {flight:?}");

    // A pause and a reload each act in their message's round, the clock standing still; a
    // resume and a reload without a rate finish the uploads.
    let paused = Stopwatch::start();
    app.send(&ToAddon::Pause);
    app.status(SOON, |status| status.activity == Activity::Paused);
    println!("pause: {} ms", paused.elapsed().as_millis());
    app.send(&ToAddon::Resume);
    walk_until(&steps, &recorder, MOST, || seen(&app, is_uploading)).expect("it resumes");
    rig.save(&cloud_on(&rig, &server, &prefix, None));
    let reloaded = Stopwatch::start();
    app.invoke("reload_settings", None);
    app.status(SOON, |status| !is_uploading(status));
    println!("reload: {} ms", reloaded.elapsed().as_millis());
    let finished = walk_until(&steps, &recorder, MOST, || {
        seen(&app, |status| {
            status.activity == Activity::Waiting
                && status.waiting == 0
                && status.in_flight.is_none()
        })
    });
    finished.expect("both clips go up");

    // Both clips are up, verified and recorded; the journal is gone, the videos stay.
    let target = server.target(&prefix, false);
    for (video, len) in [(&big, BIG), (&small, SMALL)] {
        copy_is_up(&rig, &target, video, len);
    }
    assert!(!journal.exists(), "the journal went once the copy was recorded");
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}

/// The line measures itself at setup, again when asked, never during a game, and leaves nothing in
/// the bucket. Prints the test's duration and what it found. It runs on the real clock, about four
/// minutes: a measurement times a real upload (module doc, Time), so the minutes without a game and
/// each test's upload run in real seconds. It waits for the uploader's status messages alone; the
/// bounds are hang guards.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_the_line_measures_itself_at_setup_and_again_when_asked_but_never_during_a_game() {
    let _watchdog = Watchdog::new("uploader measure e2e", Duration::from_mins(25));
    let server = Server::from_env();
    let rig = Rig::new("measure");
    let prefix = format!("uploader-measure-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    let probe = server.target(&prefix, false).check().expect("the local server answers");
    let place = place(&server.endpoint, &server.bucket, &prefix);
    // Nothing measured, nothing set by hand: a target right after its first passing check.
    rig.save(&rig.cloud(place, Some(checked(probe.stores_crc64nvme))));
    let clock: Arc<dyn Clock> = Arc::new(QpcClock);
    let within = |secs: i64| TimeSpan::from_secs(secs + 30);
    let video = rig.clip("big", 1, usize::try_from(BIG).unwrap(), 60, clock.wall_now());
    let target = server.target(&prefix, false);
    let left = || target.unfinished(Some(bsp_cloud::measure::OBJECT)).expect("the server lists");

    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let uploader = rig.serve_on(Arc::clone(&clock), Pacing::real());
    recorder.asked();
    let app = FakeApp::connect_now(&rig.addon_pipe);

    // Setup: after the minute without a game the measurement comes first, before the clip.
    app.waits_for(within(10), WaitReason::AfterGame.text());
    assert_eq!(rig.measured(), None);
    app.status(within(70), is_measuring);
    let (took, before) = (Stopwatch::start(), usage());
    let done = app.status(within(60), |status| !is_measuring(status));
    // The uploader saves a measurement before the round's status goes out.
    let first = rig.measured().expect("the measurement is saved");
    println!(
        "speed test: {} ms, {}; upload {} bit/s",
        took.elapsed().as_millis(),
        used(before, took.elapsed()),
        first.upload.as_bps()
    );
    assert!(first.download.is_none(), "no copy to read yet: {done:?}");
    assert!(first.upload >= Bitrate::from_mbps(1), "{first:?}");
    assert!(left().is_empty(), "the measurement's upload was aborted");

    // The clip goes up; with its verified copy the download rate follows by itself.
    let second = measured_when(&rig, &app, within(240), |measured| measured.download.is_some());
    println!("download {} bit/s", second.download.unwrap().as_bps());
    assert_eq!((second.at, second.upload), (first.at, first.upload), "the same measurement");
    assert!(CloudCopy::on(&Rig::sidecar(&video), &rig.target).is_some_and(|copy| copy.verified));

    // "Measure again", and a game starts while it runs: it stops in the report's round.
    app.invoke("measure_line", None);
    app.status(within(30), is_measuring);
    let reported = Stopwatch::start();
    recorder.set(in_game());
    let stopped = app.waits_for(within(0), WaitReason::Game.text());
    println!("measurement stopped after a reported game: {} ms", reported.elapsed().as_millis());
    assert!(!is_measuring(&stopped), "{stopped:?}");
    assert_eq!(rig.measured(), Some(second), "the old measurement stands");

    // The game ends: the measurement the user asked for runs after the minute without one.
    recorder.set(RecorderState::WaitingForGame);
    let third = measured_when(&rig, &app, within(130), |measured| measured.at > second.at);
    println!(
        "tested again: upload {} bit/s, download {:?} bit/s",
        third.upload.as_bps(),
        third.download.map(Bitrate::as_bps)
    );
    assert_eq!(third.download, second.download, "the same line keeps its download rate");
    assert!(left().is_empty(), "nothing of any measurement is left in the bucket");

    copy_is_up(&rig, &target, &video, BIG);
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}

/// The wait during a game: the uploader wakes on the recorder's status, once a second, and for
/// 30 s of its clock asks nobody, the recorder included. A loopback listener only, no server.
/// Its CPU is measured on the program alone (`shipped.rs`,
/// `process_the_waiting_program_uses_almost_no_cpu`).
#[test]
fn waiting_during_a_game_asks_nobody_and_dials_nothing() {
    let _watchdog = Watchdog::new("uploader game wait", Duration::from_mins(2));
    let rig = Rig::new("gamewait");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    let steps = steps();
    rig.clip("old", 1, 4096, 40, steps.wall_now());
    let recorder = FakeRecorder::start(&rig.recorder_pipe, in_game());
    let uploader = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    app.waits_for(SOON, WaitReason::Game.text());
    let asked = recorder.queries();
    walk(&steps, &recorder, 30);
    assert_eq!(recorder.queries(), asked, "the recorder is asked nothing during a game");
    assert_eq!(target.connections(), 0);
    app.send(&ToAddon::Shutdown);
    assert_eq!(uploader.ended(SOON), Ended::Stopped);
}

/// A clip of 128 blocks for the stream's check.
const STREAMED: u64 = 256 * MIB;
/// Cold seeks per phase of the stream's check.
const SEEKS: u64 = 8;

/// Cold seeks to `blocks` on `now`: the median and the slowest, in milliseconds.
fn seeks(now: &File, stream: u32, blocks: impl Iterator<Item = u64>) -> (u128, u128) {
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let mut times: Vec<TimeSpan> = blocks
        .map(|block| {
            let (took, status) = ask_block(now, stream, block, &mut into);
            assert_eq!(status, BlockStatus::Ok, "block {block}");
            took
        })
        .collect();
    times.sort_unstable();
    let ms = |span: TimeSpan| u128::try_from(span.as_hns()).unwrap_or(0) / 10_000;
    (ms(times[times.len() / 2]), ms(times[times.len() - 1]))
}

/// Playback across the boundary and the end of a stream: a clip only in the bucket streams on the
/// add-on's data pipes, a seek's block on the wanted pipe does not wait behind the read-ahead on
/// the other one, and the add-on's end fails a read on an open pipe at once instead of leaving it
/// waiting. Prints the cold seeks with an idle and with a busy read-ahead and the time from the end
/// to the failed read.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_a_seek_in_a_streamed_clip_does_not_wait_for_the_read_ahead_and_the_end_fails_reads() {
    let _watchdog = Watchdog::new("stream e2e", Duration::from_mins(15));
    let server = Server::from_env();
    let rig = Rig::new("stream");
    let prefix = format!("addon-stream-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    rig.save(&cloud_on(&rig, &server, &prefix, None));
    let steps = steps();
    let video = rig.clip("streamed", 7, usize::try_from(STREAMED).unwrap(), 60, steps.wall_now());
    let clip = Rig::sidecar(&video).id.to_string();
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let addon = rig.serve(&steps);
    let app = FakeApp::connect(&rig.addon_pipe, &steps);
    recorder.heard(&steps);
    let changed = |message| matches!(message, FromAddon::ClipChanged { clip: c } if c == clip);
    let up = walk_until(&steps, &recorder, MOST, || app.pending(|m| changed(m).then_some(())));
    up.expect("the clip goes up");

    let blocks = STREAMED / u64::try_from(BLOCK_LEN).unwrap();
    let (now, _ahead) = open_cold(&rig, &app, 1, &clip);
    let idle = seeks(&now, 1, (0..SEEKS).map(|seek| blocks - 1 - seek * 8));
    app.send(&ToAddon::CloseStream { stream: 1 });

    let (now, ahead) = open_cold(&rig, &app, 2, &clip);
    let reading = Arc::new(AtomicBool::new(true));
    let (first_read, read) = mpsc::channel();
    let reader = {
        let reading = Arc::clone(&reading);
        std::thread::spawn(move || {
            let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
            let mut block = 0;
            while reading.load(Ordering::Relaxed) && block < blocks {
                ask_block(&ahead, 2, block, &mut into);
                if block == 0 {
                    let _test_gone = first_read.send(());
                }
                block += 1;
            }
            block
        })
    };
    // The seeks start while the read-ahead is busy: after its first answered block.
    read.recv_timeout(support::real(SOON)).expect("the read-ahead reads");
    let busy = seeks(&now, 2, (0..SEEKS).map(|seek| blocks - 5 - seek * 8));
    reading.store(false, Ordering::Relaxed);
    let read_ahead = reader.join().expect("the read-ahead thread does not panic");
    println!(
        "cold seeks, block on the wanted pipe in ms: read-ahead idle p50 {} max {}; busy p50 {} \
         max {} ({read_ahead} blocks read ahead meanwhile)",
        idle.0, idle.1, busy.0, busy.1
    );

    let ended_at = Stopwatch::start();
    app.send(&ToAddon::Shutdown);
    assert_eq!(addon.ended(SOON), Ended::Stopped);
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let mut pipe = &now;
    let failed = data::write_request(&mut pipe, BlockRequest { stream: 2, track: 0, block: 0 })
        .and_then(|()| data::read_answer_into(&mut pipe, &mut into));
    println!("a read after the add-on's end failed after {} ms", ended_at.elapsed().as_millis());
    assert!(failed.is_err(), "the pipe is closed: {failed:?}");
    copy_is_up(&rig, &server.target(&prefix, false), &video, STREAMED);
}
