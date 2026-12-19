//! The add-on as it ships:
//!
//! - **The layout** `scripts/ship.ps1` lays out, as the base discovers it: the base alone at the
//!   top, the add-on a package of its own (`ship_` test, the folder in `BSP_ADDON_SHIP`).
//! - **Playback across the boundary** with the add-on's program as a process of its own against the
//!   local S3 server: the first block after an open and a seek across its data pipes against the
//!   same reads in process (`bsp_cloud::source`, as the app read before add-ons) and against a
//!   local file, and a killed program that fails a read at once and serves again once restarted.
//!   They are measured at the level of a block, where the boundary is; the decode after it is the
//!   app's own and the same for every source.
//! - **The contract's game clause**: while the recorder reports a game, no new connection and no
//!   byte to the bucket by the add-on itself, every connection of an automatic upload closed within
//!   5 s, an upload the user starts by hand going up, a stream the app opened still served, and a
//!   Bring back the user starts coming down and taking its copy out of the bucket while "Delete in
//!   the cloud storage" is refused. A counting proxy on loopback stands between the add-on and the
//!   server.
//! - **The program's own CPU while it waits** (PL-07): during a reported game and without a
//!   target, read on the child process alone, so no other test's work counts.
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
//! round after it, waited for with the clock standing still, and the real time it took is
//! printed. The launch's speed stays 1, which this child does not read.
//!
//! # The server
//! As for `e2e.rs` (its module doc, The server): `BSP_S3_TEST_ENDPOINT` on loopback with its
//! test keys, the bucket made by `bsp-cloud`'s own check.

#[path = "support/net.rs"]
mod net;
#[expect(dead_code, reason = "the rig and the fakes are shared with e2e.rs and process.rs")]
mod support;

use std::fs::File;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::os::windows::fs::FileExt as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use addon_cloud_s3::{Setup, TestLaunch};
use bsp_addon::block::{ANSWER_HEAD, BLOCK_LEN, BlockRequest, BlockStatus};
use bsp_addon::message::action::{BRING_BACK, DELETE_REMOTE, UPLOAD_NOW};
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_addon_kit::pacing::{Pacing, Steps};
use bsp_cloud::gate::WaitReason;
use bsp_cloud::settings::CloudSettings;
use bsp_cloud::source::{Cache, RemoteSource, StreamEnv, StreamSetup, StreamedClip};
use bsp_cloud::target::{RemoteRef, Target};
use bsp_cloud::{CloudCopy, KeyStore, files};
use bsp_ipc::data;
use bsp_media::ByteSource as _;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, QpcClock, TimeSpan};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_testkit::Watchdog;

use net::{NO_WINDOW, Server, ask_block, cloud_on, copy_is_up, open_cold};
use support::{
    FakeApp, FakeRecorder, Rig, Stepper, Stopwatch, Untouched, checked, place, real, walk,
    walk_until,
};

const MIB: u64 = 1 << 20;
/// The hang guard of a wait for one message or event.
const SOON: TimeSpan = TimeSpan::from_secs(30);
/// The hang guard of a walk, in clock seconds (`e2e.rs`, `MOST`).
const MOST: u32 = 900;
/// A step's line on the child's input, with the span in 100 ns units (module doc, Time).
const ADVANCE: &str = "advance";
/// A rest's line on the child's input, with the recorder's reports to wait for, and the
/// child's answer on its standard error once it rests.
const REST: &str = "rest";
const RESTED: &str = "bsp-shipped-rested";
/// The child's environment: the rig's parts as a test's launch (module doc, The process).
const CHILD: &str = "BSP_ADDON_GATE_CHILD";
/// A clip of 128 blocks.
const STREAMED: u64 = 256 * MIB;
/// The blocks of [`STREAMED`].
const BLOCKS: u64 = STREAMED / BLOCK_LEN as u64;
/// Blocks between two cold seeks: past the read-ahead of 8 blocks (`bsp_cloud::source::AHEAD`).
const SEEK_STRIDE: u64 = 10;
/// Cold opens, each with a seek to every [`SEEK_STRIDE`]th block from the end.
const COLD_ROUNDS: u64 = 4;
/// Seeks inside the fetched range, and the blocks that range holds.
const WARM_SEEKS: usize = 200;
const WARM_BLOCKS: u64 = 16;
/// The waiting program's CPU per second of its clock, in milliseconds (our own budget: 1 % of
/// one core, six of Windows' 15.6 ms accounting ticks over [`IDLE_SECONDS`]; it measured 0.00
/// in release and in debug).
const IDLE_CPU_MS: f64 = 10.0;
/// Clock seconds each wait of [`process_the_waiting_program_uses_almost_no_cpu`] is measured.
const IDLE_SECONDS: u32 = 10;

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
}

impl Stepper for Remote {
    fn advance(&self, span: TimeSpan) {
        self.send(&format!("{ADVANCE} {}", span.as_hns()));
    }

    /// Blocks until the child answers; the test's watchdog is the hang guard. What else the
    /// child writes on its standard error (a panic) is shown when it ends without an answer.
    #[expect(clippy::panic, reason = "a test helper that fails its test with what it saw")]
    fn wait_rest(&self, reports: u64) {
        self.send(&format!("{REST} {reports}"));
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

/// The add-on's program run by this test binary as its child (module doc, The process).
struct Program {
    child: Child,
    /// The child's clock, which the test steps (module doc, Time).
    steps: Remote,
}

impl Program {
    /// The program's CPU per second of its clock over `seconds` steps of a second, in
    /// milliseconds, while the recorder reports its state once a second as it does during a
    /// game: each step's round has ended when the next begins, so what the program does in
    /// that second is counted, and between two rounds it sleeps.
    fn cpu_per_second(&self, recorder: &FakeRecorder, seconds: u32) -> f64 {
        let cpu = || net::usage(self.child.id()).0;
        let before = cpu();
        walk(&self.steps, recorder, seconds);
        ms(cpu() - before) / f64::from(seconds)
    }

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

    /// Waits for the program to end; the test's watchdog is the hang guard.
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
            match line.split_once(' ') {
                Some((ADVANCE, hns)) => {
                    steps.advance(TimeSpan::from_hns(hns.parse().expect("a span")));
                }
                Some((REST, reports)) => {
                    steps.wait_rest(reports.parse().expect("a count"));
                    let _parent_gone = writeln!(answer, "{RESTED}").and_then(|()| answer.flush());
                }
                _ => panic!("not a line of the parent's: {line}"),
            }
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
    let steps = Steps::new(QpcClock.now(), QpcClock.wall_now());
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

/// The program's own CPU while it waits (PL-07): during a reported game
/// with a target set up and a clip due, and with no target while the app's settings page may
/// set one up. Either way it sleeps in its mailbox until the next message or retry, so it stays
/// under [`IDLE_CPU_MS`] per second of its clock, a second being one round on the recorder's
/// report and the clock's step. Prints both numbers.
#[test]
#[ignore = "process: measures the add-on's program as a child, 2 x 10 rounds"]
fn process_the_waiting_program_uses_almost_no_cpu() {
    let _watchdog = Watchdog::new("idle cpu", Duration::from_mins(5));
    let rig = Rig::new("idlecpu");
    let target = Untouched::listen();
    rig.store_keys("test-access", "test-secret-0001");
    rig.save(&rig.cloud(place(&target.endpoint, "clips", ""), Some(checked(false))));
    rig.clip("old", 1, 4096, 40, QpcClock.wall_now());
    let recorder = FakeRecorder::start(&rig.recorder_pipe, in_game());
    let (program, app) = started(&rig, &recorder);
    app.waits_for(SOON, WaitReason::Game.text());
    let in_game = program.cpu_per_second(&recorder, IDLE_SECONDS);

    rig.save(&CloudSettings::default());
    app.invoke("reload_settings", None);
    app.waits_for(SOON, WaitReason::NoTarget.text());
    recorder.set(RecorderState::WaitingForGame);
    let no_target = program.cpu_per_second(&recorder, IDLE_SECONDS);
    println!(
        "the waiting program: {in_game:.2} ms CPU per second during a game, {no_target:.2} \
         without a target ({IDLE_SECONDS} rounds each)"
    );
    assert_eq!(target.connections(), 0, "nothing dialled");
    assert!(in_game < IDLE_CPU_MS, "{in_game:.2} ms CPU per second during a game");
    assert!(no_target < IDLE_CPU_MS, "{no_target:.2} ms CPU per second without a target");
    app.send(&ToAddon::Shutdown);
    program.ended();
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

/// Milliseconds of `span`, with two decimals.
#[expect(clippy::cast_precision_loss, reason = "a printed number")]
fn ms(span: TimeSpan) -> f64 {
    span.as_hns() as f64 / 10_000.0
}

/// The median, the 99th percentile and the slowest of `times`, in milliseconds, as text.
fn spread(times: &mut [TimeSpan]) -> String {
    times.sort_unstable();
    let at = |share: usize| times[(times.len() - 1) * share / 100];
    format!(
        "p50 {:.2} p99 {:.2} max {:.2} ms (n={})",
        ms(at(50)),
        ms(at(99)),
        ms(times[times.len() - 1]),
        times.len()
    )
}

/// The cold seeks of round `round`: every [`SEEK_STRIDE`]th block from the clip's end.
fn cold_blocks(blocks: u64, round: u64) -> impl Iterator<Item = u64> {
    (0..blocks / SEEK_STRIDE).map(move |seek| blocks - 1 - round - seek * SEEK_STRIDE)
}

/// [`WARM_SEEKS`] blocks among the first [`WARM_BLOCKS`], in a fixed shuffled order.
fn warm_blocks() -> Vec<u64> {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    (0..WARM_SEEKS)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % WARM_BLOCKS
        })
        .collect()
}

/// The same reads in process: a `RemoteSource` of the copy, as the app read a clip in the
/// bucket before add-ons. The first block after an open and the cold seeks, a fresh cache each
/// round.
fn in_process(rig: &Rig, server: &Server, prefix: &str, copy: &CloudCopy, video: &Path) -> String {
    let target: Arc<dyn Target> = Arc::new(server.target(prefix, false));
    let clock: Arc<dyn Clock> = Arc::new(QpcClock);
    let mut buffer = vec![0_u8; BLOCK_LEN];
    let (mut first, mut cold) = (Vec::new(), Vec::new());
    for round in 0..COLD_ROUNDS {
        let root = rig.paths.local_dir().join(format!("in-process-{round}"));
        let cache = Cache::open(root, ByteSize::from_gib(1), Arc::clone(&clock));
        let clip = StreamedClip {
            clip: Rig::sidecar(video).id,
            copy,
            path: video,
            bitrate: Bitrate::from_mbps(400),
        };
        let env = StreamEnv {
            clock: Arc::clone(&clock),
            placement: Arc::new(|| {}),
            game: Arc::new(|| false),
            setup: StreamSetup::default(),
        };
        let watch = Stopwatch::start();
        let (source, stream) =
            RemoteSource::open(Arc::clone(&target), &cache, &clip, env).expect("the copy opens");
        source.read_at(0, &mut buffer).expect("the first block reads");
        first.push(watch.elapsed());
        for block in cold_blocks(BLOCKS, round) {
            let watch = Stopwatch::start();
            source.read_at(block * BLOCK_LEN as u64, &mut buffer).expect("a block reads");
            cold.push(watch.elapsed());
        }
        stream.close();
    }
    format!("open {}; cold seek {}", spread(&mut first), spread(&mut cold))
}

/// The same reads from the local file: the first block, and the warm seeks.
fn local(video: &Path) -> String {
    let mut buffer = vec![0_u8; BLOCK_LEN];
    let watch = Stopwatch::start();
    let file = File::open(video).expect("the video is there");
    file.seek_read(&mut buffer, 0).expect("it reads");
    let mut first = [watch.elapsed()];
    let mut warm: Vec<TimeSpan> = warm_blocks()
        .into_iter()
        .map(|block| {
            let watch = Stopwatch::start();
            file.seek_read(&mut buffer, block * BLOCK_LEN as u64).expect("it reads");
            watch.elapsed()
        })
        .collect();
    format!("open {}; warm seek {}", spread(&mut first), spread(&mut warm))
}

/// Removes the add-on's block cache, so the next open of a stream starts cold.
fn empty_cache(rig: &Rig) {
    let cache = files::cache_dir(&rig.paths);
    if cache.exists() {
        std::fs::remove_dir_all(&cache).expect("the test's own cache folder can be removed");
    }
}

/// Opens stream `stream` and times it to the first block's answer on the wanted pipe.
fn open_and_first(rig: &Rig, app: &FakeApp, stream: u32, clip: &str) -> (File, File, TimeSpan) {
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let watch = Stopwatch::start();
    let (now, ahead) = open_cold(rig, app, stream, clip);
    let (_, status) = ask_block(&now, stream, 0, &mut into);
    assert_eq!(status, BlockStatus::Ok);
    (now, ahead, watch.elapsed())
}

/// The program killed while a reader streams on stream `stream`: the reader's read and a
/// new request fail, neither waits for an answer that never comes (the test's watchdog is the
/// hang guard). Prints how long each took after the kill.
#[expect(clippy::print_stdout, reason = "a number of the test it belongs to")]
fn kill_mid_stream(rig: &Rig, app: &FakeApp, program: Program, clip: &str, stream: u32) {
    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let (now, ahead, _) = open_and_first(rig, app, stream, clip);
    let (answered, first) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
        let mut pipe = &ahead;
        let mut block = 0;
        loop {
            let asked = data::write_request(&mut pipe, BlockRequest { stream, track: 0, block })
                .and_then(|()| data::read_answer_into(&mut pipe, &mut into));
            if asked.is_err() {
                return (block, QpcClock.now());
            }
            if block == 0 {
                let _test_gone = answered.send(());
            }
            block = (block + 1) % BLOCKS;
        }
    });
    // The kill comes while the reader streams: after its first answered block.
    first.recv_timeout(real(SOON)).expect("the reader streams");
    let killed = QpcClock.now();
    program.kill();
    let gone = Stopwatch::start();
    let mut pipe = &now;
    let failed = data::write_request(&mut pipe, BlockRequest { stream, track: 0, block: 0 })
        .and_then(|()| data::read_answer_into(&mut pipe, &mut into));
    let (read, stopped_at) = reader.join().expect("the reader does not panic");
    println!(
        "kill mid-stream: the reader's read failed {:.2} ms after the kill ({read} blocks \
         read), a new request after {:.2} ms",
        ms(stopped_at.since(killed)),
        ms(gone.elapsed())
    );
    assert!(failed.is_err(), "a read after the kill fails: {:?}", failed.map(|a| a.status));
}

/// Playback across the boundary against the real add-on in a process of its own (module doc).
/// Prints each across the boundary beside its baseline; asserts that every block is served,
/// that a killed program fails a read instead of leaving it waiting and that a restarted one
/// serves again.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_the_add_ons_program_serves_blocks_as_in_process_and_its_kill_fails_reads_at_once() {
    let _watchdog = Watchdog::new("shipped stream", Duration::from_mins(20));
    let server = Server::from_env();
    let rig = Rig::new("shipped");
    let prefix = format!("addon-shipped-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    rig.save(&cloud_on(&rig, &server, &prefix, None));
    let video =
        rig.clip("streamed", 9, usize::try_from(STREAMED).unwrap(), 60, QpcClock.wall_now());
    let clip = Rig::sidecar(&video).id.to_string();
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let (program, app) = started(&rig, &recorder);
    let changed = |message| matches!(message, FromAddon::ClipChanged { clip: c } if c == clip);
    let up = walk_until(&program.steps, &recorder, MOST, || {
        app.pending(|message| changed(message).then_some(()))
    });
    up.expect("the clip goes up");
    let copy = CloudCopy::on(&Rig::sidecar(&video), &rig.target).expect("the copy is recorded");

    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let (mut first, mut cold) = (Vec::new(), Vec::new());
    let mut stream = 0;
    for round in 0..COLD_ROUNDS {
        stream += 1;
        empty_cache(&rig);
        let (now, _ahead, opened) = open_and_first(&rig, &app, stream, &clip);
        first.push(opened);
        for block in cold_blocks(BLOCKS, round) {
            let (took, status) = ask_block(&now, stream, block, &mut into);
            assert_eq!(status, BlockStatus::Ok, "block {block}");
            cold.push(took);
        }
        app.send(&ToAddon::CloseStream { stream });
    }
    stream += 1;
    let (now, _ahead, warm_open) = open_and_first(&rig, &app, stream, &clip);
    for block in 0..WARM_BLOCKS {
        assert_eq!(ask_block(&now, stream, block, &mut into).1, BlockStatus::Ok);
    }
    let mut warm: Vec<TimeSpan> = warm_blocks()
        .into_iter()
        .map(|block| {
            let (took, status) = ask_block(&now, stream, block, &mut into);
            assert_eq!(status, BlockStatus::Ok, "block {block}");
            took
        })
        .collect();
    app.send(&ToAddon::CloseStream { stream });
    println!("across the pipe: open cold {}; cold seek {}", spread(&mut first), spread(&mut cold));
    println!(
        "across the pipe: open with the start fetched {:.2} ms; warm seek {}",
        ms(warm_open),
        spread(&mut warm)
    );
    println!("in process: {}", in_process(&rig, &server, &prefix, &copy, &video));
    println!("local file: {}", local(&video));

    kill_mid_stream(&rig, &app, program, &clip, stream + 1);
    drop(app);

    // A recorder of its own for the new program: the reports a rest counts are its own.
    drop(recorder);
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let restarted = Stopwatch::start();
    let (program, app) = started(&rig, &recorder);
    let (_now, _ahead, _) = open_and_first(&rig, &app, 1, &clip);
    println!("restarted: the first block after {:.2} ms", ms(restarted.elapsed()));
    app.send(&ToAddon::Shutdown);
    program.ended();
    copy_is_up(&rig, &server.target(&prefix, false), &video, STREAMED);
}

/// What a [`Proxy`] counted: the connections opened, those still open, and the bytes towards
/// the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    opened: u32,
    open: i32,
    sent: u64,
}

/// The counts and their change, which a test waits on.
#[derive(Default)]
struct Counted {
    counts: Mutex<Counts>,
    changed: Condvar,
}

impl Counted {
    fn change(&self, change: impl FnOnce(&mut Counts)) {
        change(&mut self.counts.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    fn now(&self) -> Counts {
        *self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A loopback proxy in front of the server that counts what the add-on sends past it.
struct Proxy {
    endpoint: String,
    counted: Arc<Counted>,
}

impl Proxy {
    fn to(server: &str) -> Self {
        let port: u16 = server
            .trim_end_matches('/')
            .rsplit(':')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("the server's endpoint names its port");
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect("bound").port());
        let counted = Arc::new(Counted::default());
        let counts = Arc::clone(&counted);
        std::thread::spawn(move || {
            for client in listener.incoming().filter_map(Result::ok) {
                counts.change(|counts| counts.opened += 1);
                let Ok(upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, port)) else {
                    continue;
                };
                counts.change(|counts| counts.open += 1);
                let ends = Arc::new(AtomicU32::new(0));
                for (from, to, towards) in [
                    (client.try_clone(), upstream.try_clone(), true),
                    (upstream.try_clone(), client.try_clone(), false),
                ] {
                    let (Ok(from), Ok(to)) = (from, to) else { continue };
                    let (ends, counts) = (Arc::clone(&ends), Arc::clone(&counts));
                    std::thread::spawn(move || pump(from, to, towards, &ends, &counts));
                }
            }
        });
        Self { endpoint, counted }
    }

    fn now(&self) -> Counts {
        self.counted.now()
    }

    /// Blocks until `wanted` holds for the counts; fails the test after `within`, a hang
    /// guard.
    fn until(&self, within: TimeSpan, wanted: impl Fn(&Counts) -> bool) -> Counts {
        let counted = &self.counted;
        let held = counted.counts.lock().unwrap_or_else(PoisonError::into_inner);
        let (held, timeout) = counted
            .changed
            .wait_timeout_while(held, real(within), |now| !wanted(now))
            .unwrap_or_else(PoisonError::into_inner);
        assert!(!timeout.timed_out(), "the proxy's counts stayed {:?} for {within}", *held);
        *held
    }
}

/// Copies `from` to `to` until either side ends, then closes both; `towards` counts the bytes
/// towards the server. The second of a connection's two pumps to end counts it closed.
fn pump(
    mut from: TcpStream,
    mut to: TcpStream,
    towards: bool,
    ends: &AtomicU32,
    counted: &Counted,
) {
    let mut buffer = vec![0_u8; 64 * 1024];
    while let Ok(read @ 1..) = from.read(&mut buffer) {
        if to.write_all(&buffer[..read]).is_err() {
            break;
        }
        if towards {
            counted.change(|counts| counts.sent += read as u64);
        }
    }
    let _closed = from.shutdown(Shutdown::Both);
    let _closed = to.shutdown(Shutdown::Both);
    if ends.fetch_add(1, Ordering::SeqCst) == 1 {
        counted.change(|counts| counts.open -= 1);
    }
}

/// Walks the clock until the upload under way has sent `bytes`.
fn flight_past(app: &FakeApp, (steps, recorder): (&Remote, &FakeRecorder), bytes: u64) {
    let past = |status: &bsp_addon::message::Status| {
        status.in_flight.as_ref().is_some_and(|flight| flight.done >= bytes)
    };
    let going = walk_until(steps, recorder, MOST, || {
        app.pending(|message| match message {
            FromAddon::Status(status) => past(&status).then_some(()),
            _ => None,
        })
    });
    going.expect("the upload goes on");
}

/// "Upload now" on `own` while `recorder` reports a game: the user's clip goes up
/// through `proxy`; after it the add-on waits for the game again and, over three seconds of
/// its clock, dials nothing by itself. The proxy's counts at the end.
fn the_owners_upload_goes(
    (app, steps): (&FakeApp, &Remote),
    recorder: &FakeRecorder,
    proxy: &Proxy,
    own: ClipId,
) -> Counts {
    let before = proxy.now();
    app.invoke(UPLOAD_NOW, Some(own));
    let is_own =
        |message| matches!(message, FromAddon::ClipChanged { clip } if clip == own.to_string());
    let up =
        walk_until(steps, recorder, MOST, || app.pending(|message| is_own(message).then_some(())));
    up.expect("the user's clip goes up");
    let now = proxy.now();
    let by_hand = (now.opened - before.opened, now.sent - before.sent);
    assert!(by_hand.0 > 0 && by_hand.1 >= MIB, "the user's upload went through the proxy");
    recorder.report();
    app.waits_for(SOON, WaitReason::Game.text());
    let after = proxy.now();
    walk(steps, recorder, 3);
    let later = proxy.now();
    assert_eq!((later.opened, later.sent), (after.opened, after.sent), "the automatic one waits");
    after
}

/// "Move back to this PC" on the clip at `video`, which is up and whose video then leaves this PC,
/// while the recorder reports a game: the video comes back through `proxy` as it was, and the clip
/// is moved: its copy is gone from `target` and from the sidecar. "Delete in the cloud storage" is
/// refused then and dials nothing.
fn the_owners_bring_back_goes(
    (app, steps, recorder): (&FakeApp, &Remote, &FakeRecorder),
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
    let ended = walk_until(steps, recorder, MOST, || app.pending(sentence_of));
    assert_eq!(ended.expect("the Bring back ends"), moved);
    let opened = proxy.now().opened;
    assert!(opened > before, "the user's Bring back went through the proxy");
    assert!(std::fs::read(video).expect("the video is back") == was, "the clip's own bytes");
    assert_eq!(Rig::sidecar(video).copies, [], "moved back: the sidecar names no copy");
    let gone = |object: String| target.stat(&RemoteRef::named(object)).is_err();
    assert!(gone(copy.object.clone()), "moved back: the video is gone from the bucket");
    assert!(gone(copy.sibling("json").expect("a video's name has a sibling")), "its sidecar too");
    app.invoke(DELETE_REMOTE, Some(own));
    let refused = app.message(SOON, sentence_of);
    assert!(refused.starts_with("Not while a game runs"), "{refused}");
    assert_eq!(proxy.now().opened, opened, "a refused action dials nothing");
}

/// The contract's game clause for `cloud-s3` (module doc): an automatic upload under way when the
/// recorder reports a game closes its connections within 5 s (here before the clock moves at all:
/// the report's own round closes them); then the add-on by itself opens no connection and sends no
/// byte while the game is reported. What the user asks for goes: the clip of "Upload now" goes up
/// and is verified while the automatic one behind it still waits, the stream the app opens is
/// served, and "Bring back to this PC" brings that clip's video back.
#[test]
#[ignore = "net: needs the local S3 server (BSP_S3_TEST_ENDPOINT, loopback) and its bucket"]
fn net_while_a_game_is_reported_only_the_owners_upload_and_stream_dial() {
    let _watchdog = Watchdog::new("game gate", Duration::from_mins(15));
    let server = Server::from_env();
    let proxy = Proxy::to(&server.endpoint);
    let via = Server { endpoint: proxy.endpoint.clone(), ..Server::from_env() };
    let rig = Rig::new("gamegate");
    let prefix = format!("addon-gamegate-{}", std::process::id());
    rig.store_keys(&server.access_key, &server.secret_key);
    // 8 Mbit/s of the clock: the big clip is still going up when the game starts.
    rig.save(&cloud_on(&rig, &via, &prefix, Some(Bitrate::from_mbps(8))));
    let wall = QpcClock.wall_now();
    let small = rig.clip("small", 1, usize::try_from(MIB).unwrap(), 60, wall);
    let big = rig.clip("big", 2, usize::try_from(48 * MIB).unwrap(), 40, wall);
    let own = rig.clip("own", 3, usize::try_from(MIB).unwrap(), 1, wall);
    let small_id = Rig::sidecar(&small).id.to_string();
    let recorder = FakeRecorder::start(&rig.recorder_pipe, RecorderState::WaitingForGame);
    let (program, app) = started(&rig, &recorder);
    let steps = &program.steps;
    let changed = |message| matches!(message, FromAddon::ClipChanged { clip: c } if c == small_id);
    let up = walk_until(steps, &recorder, MOST, || {
        app.pending(|message| changed(message).then_some(()))
    });
    up.expect("the small clip goes up");
    flight_past(&app, (steps, &recorder), 2 * MIB);
    let before = proxy.now();

    // The report's own round closes every connection: the clock stands still meanwhile.
    let reported = Stopwatch::start();
    recorder.set(in_game());
    proxy.until(SOON, |counts| counts.open == 0);
    let closed = reported.elapsed();
    app.waits_for(SOON, WaitReason::Game.text());
    let held = proxy.now();
    walk(steps, &recorder, 10);
    let after = proxy.now();
    println!(
        "game gate: before the game {} connections opened, {} open, {} bytes sent; every \
         connection closed {:.0} ms after the report; during 10 s of the game {} new \
         connections, {} bytes",
        before.opened,
        before.open,
        before.sent,
        ms(closed),
        after.opened - held.opened,
        after.sent - held.sent
    );
    assert!(before.open > 0, "the upload was under way through the proxy");
    assert_eq!(after, held, "no connection and no byte while the game is reported");

    let own_id = Rig::sidecar(&own).id;
    let asked = Stopwatch::start();
    let owners = the_owners_upload_goes((&app, steps), &recorder, &proxy, own_id);
    println!(
        "game gate: the user's upload during the game: {} connections, {} bytes, {:.0} ms with \
         the 3 s after it",
        owners.opened - after.opened,
        owners.sent - after.sent,
        ms(asked.elapsed())
    );
    assert_eq!(Rig::sidecar(&big).copies, [], "the big clip, due by its age, is not up");

    let mut into = vec![0_u8; BLOCK_LEN + ANSWER_HEAD];
    let (now, _ahead) = open_cold(&rig, &app, 1, &small_id);
    let mut pipe = &now;
    data::write_request(&mut pipe, BlockRequest { stream: 1, track: 0, block: 0 })
        .expect("the add-on serves the pipe");
    let answer = data::read_answer_into(&mut pipe, &mut into).expect("the add-on answers");
    assert_eq!(answer.status, BlockStatus::Ok, "the stream the app opened is served");
    let len = usize::try_from(answer.len).unwrap();
    let local = std::fs::read(&small).expect("the video stays");
    assert_eq!(&into[ANSWER_HEAD..ANSWER_HEAD + len], &local[..len], "the clip's own bytes");
    println!(
        "during the game the stream opened {} connections",
        proxy.now().opened - owners.opened
    );
    app.send(&ToAddon::CloseStream { stream: 1 });

    let target = server.target(&prefix, false);
    the_owners_bring_back_goes((&app, steps, &recorder), (&proxy, &target), (&rig, &own));
    recorder.report();

    app.send(&ToAddon::Shutdown);
    program.ended();
    copy_is_up(&rig, &target, &small, MIB);
}
