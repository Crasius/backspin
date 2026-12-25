//! The add-on as it ships:
//!
//! - **The layout** `scripts/ship.ps1` lays out, as the base discovers it: the base alone at the
//!   top, the add-on a package of its own (`ship_` test, the folder in `BSP_ADDON_SHIP`).
//! - **Playback across the boundary** with the add-on's program as a process of its own against the
//!   local S3 server: every block is served, and a killed program fails a read at once and serves
//!   again once restarted.
//! - **The contract's game clause**: while the recorder reports a game, no new connection and no
//!   byte to the bucket by the add-on itself, every connection of an automatic upload closed, an
//!   upload the user starts by hand going up, a stream the app opened still served, and a Bring
//!   back the user starts coming down and taking its copy out of the bucket while "Delete in the
//!   cloud storage" is refused. A proxy on loopback stands between the add-on and the server
//!   (`support/proxy.rs`).
//!
//! # The process
//! The program takes the user's folders, pipes and key store unless it was built with the
//! feature `test-launch`, which these tests do not need. The child here is this test binary,
//! started again without a window to run [`child_addon_program`]: `addon_cloud_s3::serve` in its
//! own process, with the folders, pipe names, marker and key root of the parent's rig passed as
//! a test's launch (`addon_cloud_s3::TestLaunch`). That is the program's code but `main`.
//!
//! # Time
//! The child runs on a clock the parent steps, as the in-process tests do (`support`, module
//! doc): a step and the wait for the add-on's rest cross the process boundary as one line each
//! on the child's standard input ([`Remote`]), and the child answers a rest on its standard
//! error, which nothing else of the harness writes to. The child's first rest says that its
//! pipe stands. No wait here is a time: what the product bounds in time is one message and the
//! round after it, waited for with the clock standing still.
//! The launch's speed stays 1, which this child does not read.
//!
//! # The server
//! As for `e2e.rs` (its module doc, The server): `BSP_S3_TEST_ENDPOINT` on loopback with its
//! test keys, the bucket made by `bsp-cloud`'s own check.

#[path = "support/net.rs"]
mod net;
#[path = "support/proxy.rs"]
#[expect(dead_code, reason = "only e2e.rs lets the held requests go")]
mod proxy;
#[expect(dead_code, reason = "the rig and the fakes are shared with e2e.rs and process.rs")]
mod support;

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use addon_cloud_s3::{Setup, TestLaunch};
use bsp_addon::block::{ANSWER_HEAD, BLOCK_LEN, BlockStatus};
use bsp_addon::message::action::{BRING_BACK, DELETE_REMOTE, UPLOAD_NOW};
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_addon_kit::pacing::{Pacing, Steps};
use bsp_cloud::gate::WaitReason;
use bsp_cloud::target::{RemoteRef, Target};
use bsp_cloud::{CloudCopy, KeyStore};
use bsp_i18n::Language;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, TimeSpan};

use net::{Server, ask_block, changed, cloud_on, copy_is_up, open_cold};
use proxy::Proxy;
use support::{FakeApp, FakeRecorder, Rig, Stepper, WALL, open_the_gates, steps, walk};

const MIB: u64 = 1 << 20;
/// No console window for a child (`CREATE_NO_WINDOW`).
const NO_WINDOW: u32 = 0x0800_0000;
/// A step's line on the child's input, with the span in 100 ns units (module doc, Time).
const ADVANCE: &str = "advance";
/// A rest's line on the child's input, with the recorder's reports to wait for, and the
/// child's answer on its standard error once it rests; the same after answers of its own threads.
const REST: &str = "rest";
const ANSWERS: &str = "answers";
const RESTED: &str = "bsp-shipped-rested";
/// The child's environment: the rig's parts as a test's launch (module doc, The process).
const CHILD: &str = "BSP_ADDON_GATE_CHILD";
fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

/// The parent's end of the child's clock (module doc, Time): a step is a line to the child, a
/// rest a line and the child's answer.
struct Remote {
    to: Mutex<ChildStdin>,
    from: Mutex<BufReader<ChildStderr>>,
}

impl Remote {
    fn send(&self, line: &str) {
        let mut to = self.to.lock().unwrap_or_else(PoisonError::into_inner);
        writeln!(to, "{line}").and_then(|()| to.flush()).expect("the add-on's program reads");
    }

    /// Sends `line` and blocks until the child answers that it rests. What else the child writes on
    /// its standard error (a panic) is shown when it ends without an answer.
    #[expect(clippy::panic, reason = "a test helper that fails its test with what it saw")]
    fn rested(&self, line: &str) {
        self.send(line);
        let mut from = self.from.lock().unwrap_or_else(PoisonError::into_inner);
        let mut seen = String::new();
        loop {
            let mut line = String::new();
            match from.read_line(&mut line) {
                Ok(1..) if line.trim_end() == RESTED => return,
                Ok(1..) => seen.push_str(&line),
                Ok(0) | Err(_) => panic!("the add-on's program ended without a rest: {seen}"),
            }
        }
    }
}

impl Stepper for Remote {
    fn advance(&self, span: TimeSpan) {
        self.send(&format!("{ADVANCE} {}", span.as_hns()));
    }

    fn wait_rest(&self, reports: u64) {
        self.rested(&format!("{REST} {reports}"));
    }

    fn wait_answers(&self, answers: u64) {
        self.rested(&format!("{ANSWERS} {answers}"));
    }
}

/// The add-on's program run by this test binary as its child (module doc, The process).
struct Program {
    child: Child,
    /// The child's clock, which the test steps (module doc, Time).
    steps: Remote,
}

impl Program {
    /// Starts the program and waits for its first rest: its pipe stands then.
    fn start(rig: &Rig) -> Self {
        let launch = TestLaunch {
            paths: rig.paths.clone(),
            recorder_pipe: rig.recorder_pipe.clone(),
            addon_pipe: rig.addon_pipe.clone(),
            data_pipes: rig.data_pipes.clone(),
            instance: rig.instance.clone(),
            key_root: rig.key_root.clone(),
            speed: 1,
        };
        let exe = std::env::current_exe().expect("the test binary has a path");
        let mut child = Command::new(exe)
            .args(["--exact", "child_addon_program", "--ignored", "--test-threads=1"])
            .env(CHILD, launch.value())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(NO_WINDOW)
            .spawn()
            .expect("the test binary starts again");
        let to = child.stdin.take().expect("piped");
        let from = BufReader::new(child.stderr.take().expect("piped"));
        let steps = Remote { to: Mutex::new(to), from: Mutex::new(from) };
        steps.wait_rest(0);
        Self { child, steps }
    }

    /// Kills the program and waits until it is gone.
    fn kill(mut self) {
        let _gone = self.child.kill();
        self.wait();
    }

    /// Waits for the program to end.
    fn ended(mut self) {
        self.wait();
    }

    fn wait(&mut self) {
        let _status = self.child.wait();
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _gone = self.child.kill();
            self.wait();
        }
    }
}

/// The child's end of its clock (module doc, Time): steps and rests as the parent's lines say,
/// each rest answered on the standard error. It ends with the parent's end of the input.
#[expect(clippy::panic, reason = "a line the parent never writes")]
fn follow(steps: Arc<Steps>) {
    std::thread::spawn(move || {
        let mut answer = std::io::stderr();
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let count = |count: &str| count.parse().expect("a count");
            match line.split_once(' ') {
                Some((ADVANCE, hns)) => {
                    steps.advance(TimeSpan::from_hns(hns.parse().expect("a span")));
                    continue;
                }
                Some((REST, reports)) => steps.wait_rest(count(reports)),
                Some((ANSWERS, answers)) => steps.wait_answers(count(answers)),
                _ => panic!("not a line of the parent's: {line}"),
            }
            let _parent_gone = writeln!(answer, "{RESTED}").and_then(|()| answer.flush());
        }
    });
}

/// The add-on's program for the tests here: runs only as their child (module doc, The process
/// and Time).
#[test]
#[ignore = "the add-on's program for the tests of this file, started as their child"]
fn child_addon_program() {
    let Ok(value) = std::env::var(CHILD) else { return };
    let launch = TestLaunch::parse(&value).expect("the parent passes a test's launch");
    let steps = steps();
    follow(Arc::clone(&steps));
    let setup = Setup {
        paths: launch.paths,
        clock: Arc::clone(&steps) as Arc<dyn Clock>,
        recorder_pipe: launch.recorder_pipe,
        addon_pipe: launch.addon_pipe,
        data_pipes: launch.data_pipes,
        instance: launch.instance,
        keys: KeyStore::for_tests(&launch.key_root),
        pacing: Pacing::Stepped(steps),
        system_language: Language::of_tag("en").expect("the app speaks English"),
        own_process: true,
    };
    let _ended = addon_cloud_s3::serve(setup);
}

/// Starts the program and connects the app and the recorder to it.
fn started(rig: &Rig, recorder: &FakeRecorder) -> (Program, FakeApp) {
    let program = Program::start(rig);
    let app = FakeApp::connect_now(&rig.addon_pipe);
    recorder.heard(&program.steps);
    (program, app)
}

/// `scripts/ship.ps1`'s layout (rule `rust`, Ship): the base's two programs alone at the top
/// of the ship's folder, and the S3 add-on a package in `addons\cloud-s3\` that the base's
/// discovery accepts, with the manifest this crate builds and the program it names.
#[test]
#[ignore = "ship: needs a ship's folder in BSP_ADDON_SHIP (scripts/ship.ps1)"]
fn ship_the_base_stands_alone_and_the_add_on_is_a_package_the_base_discovers() {
    let dist = PathBuf::from(std::env::var_os("BSP_ADDON_SHIP").expect("BSP_ADDON_SHIP is set"));
    let mut top: Vec<String> = std::fs::read_dir(&dist)
        .expect("the ship's folder reads")
        .filter_map(Result::ok)
        .filter(|item| item.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|item| item.file_name().to_string_lossy().into_owned())
        .collect();
    top.sort();
    assert_eq!(top, [bsp_model::exe::APP, bsp_model::exe::RECORDER], "the base alone");
    let found = bsp_store::addons::discover(&dist);
    assert_eq!(found.len(), 1, "{found:?}");
    let package = &found[0];
    assert!(package.runs_here(), "{package:?}");
    let manifest = package.manifest.as_ref().expect("accepted");
    assert_eq!(manifest, &addon_cloud_s3::manifest(), "the manifest this crate builds");
    assert_eq!(manifest.exe.as_deref(), Some(addon_cloud_s3::EXE));
    let mut files: Vec<String> = std::fs::read_dir(&package.folder)
        .expect("the package reads")
        .filter_map(Result::ok)
        .map(|item| item.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files, [addon_cloud_s3::EXE, bsp_addon::manifest::MANIFEST_FILE], "the package");
    let program = std::fs::metadata(package.folder.join(addon_cloud_s3::EXE)).expect("there");
    println!(
        "ship: Backspin.exe {} B, Backspin Recorder.exe {} B, {} {} B",
        std::fs::metadata(dist.join(bsp_model::exe::APP)).expect("there").len(),
        std::fs::metadata(dist.join(bsp_model::exe::RECORDER)).expect("there").len(),
        addon_cloud_s3::EXE,
        program.len()
    );
}

/// The program killed while a reader streams on stream 1: the reader's read and a new request
/// fail, neither waits for an answer that never comes.
fn kill_mid_stream(rig: &Rig, app: &FakeApp, program: Program, clip: &str) {
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let (now, ahead) = open_cold(rig, app, 1, clip);
    let (answered, first) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
        for block in (0..BLOCKS).cycle() {
            if ask_block(&ahead, 1, block, &mut into).is_err() {
                return;
            }
            let _told_before = answered.send(());
        }
    });
    // The kill comes while the reader streams: after its first answered block.
    first.recv().expect("the reader streams");
    program.kill();
    let failed = ask_block(&now, 1, 0, &mut into);
    assert!(failed.is_err(), "a read after the kill fails: {:?}", failed.map(|a| a.status));
    reader.join().expect("the reader's read fails too");
}

/// The blocks of the streamed clip.
const BLOCKS: u64 = 32;

/// Playback across the boundary against the real add-on in a process of its own (module doc):
/// every block is served, a killed program fails a read instead of leaving it waiting, and a
/// restarted one serves again.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_the_add_ons_program_serves_blocks_and_its_kill_fails_reads_at_once() {
    let server = Server::from_env();
    let rig = Rig::new("shipped");
    let prefix = format!("addon-shipped-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    rig.save(&cloud_on(&rig, &server, &prefix));
    let len = BLOCKS * BLOCK_LEN as u64;
    let video = rig.clip("streamed", 9, usize::try_from(len).unwrap(), 60, WALL);
    let clip = Rig::sidecar(&video).id;
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let (program, app) = started(&rig, &recorder);
    open_the_gates(&program.steps, &recorder);
    changed(&app, clip);

    let clip = clip.to_string();
    let bytes = std::fs::read(&video).expect("the video stays");
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let (now, _ahead) = open_cold(&rig, &app, 0, &clip);
    for block in (0..BLOCKS).rev() {
        let answer = ask_block(&now, 0, block, &mut into).expect("the pipe is served");
        assert_eq!(answer.status, BlockStatus::Ok, "block {block}");
        let from = usize::try_from(block).unwrap() * BLOCK_LEN;
        assert!(
            into[ANSWER_HEAD..] == bytes[from..from + BLOCK_LEN],
            "block {block}: the clip's own bytes"
        );
    }
    app.send(&ToAddon::CloseStream { stream: 0 });

    kill_mid_stream(&rig, &app, program, &clip);
    drop(app);

    // A recorder of its own for the new program: the reports a rest counts are its own.
    drop(recorder);
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let (program, app) = started(&rig, &recorder);
    let (now, _ahead) = open_cold(&rig, &app, 1, &clip);
    let answer = ask_block(&now, 1, 0, &mut into).expect("the pipe is served");
    assert_eq!(answer.status, BlockStatus::Ok, "restarted");
    app.send(&ToAddon::Shutdown);
    program.ended();
    copy_is_up(&rig, &server.target(&prefix, false), &video, len);
}

/// "Upload now" on `own` while `recorder` reports a game: the user's clip goes up
/// through `proxy`; after it the add-on waits for the game again and, over three seconds of
/// its clock, dials nothing by itself.
fn the_owners_upload_goes(
    (app, steps): (&FakeApp, &Remote),
    recorder: &FakeRecorder,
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
/// is moved: its copy is gone from `target` and from the sidecar. "Delete in the cloud storage" is
/// refused then and dials nothing.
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
        FromAddon::Done { sentence, .. } => Some(sentence.unwrap_or_default()),
        FromAddon::Failed { sentence, .. } => Some(sentence),
        _ => None,
    };
    let moved = "The clip is on this PC again and gone from the cloud storage.";
    assert_eq!(app.message(sentence_of), moved);
    let opened = proxy.now().opened;
    assert!(opened > before, "the user's Bring back went through the proxy");
    assert!(std::fs::read(video).expect("the video is back") == was, "the clip's own bytes");
    assert_eq!(Rig::sidecar(video).copies, [], "moved back: the sidecar names no copy");
    let gone = |object: String| target.stat(&RemoteRef::named(object)).is_err();
    assert!(gone(copy.object.clone()), "moved back: the video is gone from the bucket");
    assert!(gone(copy.sibling("json").expect("a video's name has a sibling")), "its sidecar too");
    app.invoke(DELETE_REMOTE, Some(own));
    let refused = app.message(sentence_of);
    assert!(refused.starts_with("Not while a game runs"), "{refused}");
    assert_eq!(proxy.now().opened, opened, "a refused action dials nothing");
}

/// The contract's game clause for `cloud-s3` (module doc): an automatic upload under way when the
/// recorder reports a game closes its connections before the clock moves at all: the report's own
/// round closes them; then the add-on by itself opens no connection and sends no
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
    rig.save(&cloud_on(&rig, &via, &prefix));
    let small = rig.clip("small", 1, usize::try_from(MIB).unwrap(), 60, WALL);
    let big = rig.clip("big", 2, usize::try_from(48 * MIB).unwrap(), 40, WALL);
    let own = rig.clip("own", 3, usize::try_from(MIB).unwrap(), 1, WALL);
    let small_id = Rig::sidecar(&small).id;
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let (program, app) = started(&rig, &recorder);
    let steps = &program.steps;
    open_the_gates(steps, &recorder);
    changed(&app, small_id);
    proxy.until(|counts| !counts.held.is_empty());
    assert!(proxy.now().open > 0, "the upload is under way through the proxy");

    // The report's own round closes every connection: the clock stands still meanwhile.
    recorder.set(in_game());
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
    let answer = ask_block(&now, 1, 0, &mut into).expect("the add-on serves the pipe");
    assert_eq!(answer.status, BlockStatus::Ok, "the stream the app opened is served");
    let len = usize::try_from(answer.len).unwrap();
    let local = std::fs::read(&small).expect("the video stays");
    assert_eq!(&into[ANSWER_HEAD..ANSWER_HEAD + len], &local[..len], "the clip's own bytes");
    app.send(&ToAddon::CloseStream { stream: 1 });

    let target = server.target(&prefix, false);
    the_owners_bring_back_goes(&app, (&proxy, &target), (&rig, &own));
    recorder.report();

    app.send(&ToAddon::Shutdown);
    program.ended();
    copy_is_up(&rig, &target, &small, MIB);
}
