//! Uploads and streams: what goes up and how it is resumed, the game gate, the hosts, and that no
//! secret leaves the program.

use std::ffi::OsString;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_addon::block::{ANSWER_HEAD, BLOCK_LEN, BlockRequest, BlockStatus};
use bsp_addon::message::action::{STOP_UPLOAD, UPLOAD_NOW};
use bsp_addon::message::status::Activity;
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_addon_kit::copies::Files;
use bsp_cloud::journal::Journal;
use bsp_cloud::target::{ByteRange, ObjectPlan, Piece, Problem, RemoteRef, Target as _};
use bsp_cloud::verify::Md5;
use bsp_ipc::data;
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_testkit::Watchdog;

use super::rig::{OWN, Rig, Running, in_game};
use super::service::Object;
use crate::addon::addon_id;
use crate::platform::{await_files, cpu_time};
use crate::target::CloudTarget;
use crate::ui::{Ask, Stand};

const GB: u64 = 1_000_000_000;
/// The parts the transfers cut (`bsp_cloud::transfer`).
const PART: usize = 16 << 20;

fn guard(name: &'static str) -> Watchdog {
    Watchdog::new(name, Duration::from_secs(90))
}

/// The gate opened and the account read.
pub fn ready(running: &Running<'_>) {
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
}

/// Reads the first block of stream `stream` of `clip` as the app's player does.
pub fn first_block(running: &Running<'_>, stream: u32, clip: u128) -> Vec<u8> {
    blocks(running, stream, clip, 1)
}

/// Reads the first `count` blocks of stream `stream` of `clip` as the app's player does.
pub fn blocks(running: &Running<'_>, stream: u32, clip: u128, count: u64) -> Vec<u8> {
    let clip = ClipId::from_u128(clip).to_string();
    running.send(&ToAddon::OpenStream { stream, clip, near: false });
    let pipe = running.message("the clip opens", |message| match message {
        FromAddon::Opened { stream: opened, tracks } if *opened == stream => {
            Some(tracks[0].pipes[0].clone())
        }
        FromAddon::StreamFailed { sentence, .. } => panic!("{sentence}"),
        _ => None,
    });
    let file = OpenOptions::new().read(true).write(true).open(pipe).expect(OWN);
    let mut pipe = &file;
    let mut read = Vec::new();
    for block in 0..count {
        data::write_request(&mut pipe, BlockRequest { stream, track: 0, block }).expect(OWN);
        let mut into = vec![0; BLOCK_LEN + ANSWER_HEAD];
        let answer = data::read_answer_into(&mut pipe, &mut into).expect(OWN);
        assert_eq!(answer.status, BlockStatus::Ok);
        let len = usize::try_from(answer.len).expect(OWN);
        read.extend_from_slice(&into[ANSWER_HEAD..ANSWER_HEAD + len]);
    }
    read
}

/// Everything the test's log held, whatever the level.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Every file under `folder` that holds `text`.
fn files_with(folder: &Path, text: &[u8]) -> Vec<String> {
    let Ok(read) = fs::read_dir(folder) else { return Vec::new() };
    read.flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return files_with(&path, text);
            }
            let bytes = fs::read(&path).unwrap_or_default();
            let holds = bytes.windows(text.len()).any(|window| window == text);
            if holds { vec![path.display().to_string()] } else { Vec::new() }
        })
        .collect()
}

/// A clip goes up by itself, its copy names the service's ids and is proven, it plays from there,
/// and nothing the program writes, logs or says holds a token or a signed address: every one the
/// stand-in gives out begins with "hush-".
#[test]
fn net_a_clip_goes_up_plays_from_there_and_no_secret_leaves_the_program() {
    let _watchdog = guard("upload and stream");
    let lines = Lines::default();
    let writer = lines.clone();
    let log = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(log).expect("one test runs in this process");
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 3_000_000);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.changed(1);
    let copy = Rig::copy(&video).expect("the copy is recorded");
    assert!(copy.verified, "the proof holds for an object of one part");
    assert_eq!(copy.beside.keys().collect::<Vec<_>>(), ["jpg", "json"]);
    let bytes = fs::read(&video).expect("the video stays on this PC");
    {
        let state = rig.service.now();
        assert_eq!(state.objects[&copy.object].bytes, bytes);
        assert_eq!(state.objects[&copy.object].name, "Test Game/clip 1.mp4");
        assert_eq!(state.problems, Vec::<String>::new());
    }
    let played = first_block(&running, 1, 1);
    assert!(!played.is_empty() && bytes.starts_with(&played), "it plays from there");
    running.send(&ToAddon::CloseStream { stream: 1 });

    let page = format!("{:?}", running.page());
    running.stop();
    let log = lines.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(!log.is_empty(), "the log was read");
    let log = String::from_utf8_lossy(&log).into_owned();
    let told = log.lines().find(|line| line.contains("hush-"));
    assert_eq!(told, None, "the log holds a secret");
    assert!(!page.contains("hush-"));
    for folder in [rig.paths.local_dir(), rig.paths.config_dir(), rig.paths.clips_dir()] {
        assert_eq!(files_with(folder, b"hush-"), Vec::<String>::new());
    }
}

/// The journals in `folder` by name, without one that is just being written beside its place.
fn kept(folder: &Path) -> Vec<(OsString, Vec<u8>)> {
    let files = fs::read_dir(folder).expect("the journals are there").flatten();
    let journals = files.filter(|file| file.path().extension().is_some_and(|ext| ext == "json"));
    journals.map(|file| (file.file_name(), fs::read(file.path()).expect(OWN))).collect()
}

/// Runs the add-on until the due clip has its first part up and the others stall, and ends it as
/// a crash would: what it had written by then stays, and no more.
fn crash(rig: &Rig) {
    rig.service.set(|state| (state.stalls_from, state.stalled) = (Some(2), 0));
    let journals = Files::new(&rig.paths, &addon_id()).journals_dir();
    fs::create_dir_all(&journals).expect(OWN);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    rig.service.until("the last parts stall", |state| {
        state.stalled >= 2 && state.uploads.values().any(|upload| upload.parts.len() == 1)
    });
    // The store has the part a moment before the journal does. The clock stands still meanwhile:
    // hours of it would run out the sign-in under the upload.
    await_files(&journals, || {
        kept(&journals).iter().any(|(name, _)| {
            Journal::load(&journals.join(name)).is_some_and(|journal| journal.bytes_done() > 0)
        })
    });
    let written = kept(&journals);
    running.stop();
    for (name, bytes) in written {
        fs::write(journals.join(name), bytes).expect(OWN);
    }
    rig.service.set(|state| state.stalls_from = None);
}

/// A program that ends in the middle of an upload goes on where it was: only the parts the store
/// lacks go. An upload whose 72 hours ran out starts over as a new one.
#[test]
fn net_an_upload_resumes_and_one_that_ran_out_starts_over() {
    let _watchdog = guard("resume");
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 2 * PART + 1000);
    crash(&rig);
    let first: Vec<String> = rig.service.now().uploads.keys().cloned().collect();
    assert_eq!((first.len(), rig.service.calls("PUT /store/part/")), (1, 3));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(5);
    running.changed(1);
    assert_eq!(Rig::copy(&video).expect("recorded").object, first[0]);
    let again = format!("PUT /store/part/{}/1", first[0]);
    assert_eq!(rig.service.calls(&again), 1, "the first part does not go again");
    running.stop();

    let second = rig.clip(2, 2 * PART + 1000);
    crash(&rig);
    let ended = rig.service.set(|state| {
        state.uploads.values_mut().for_each(|upload| upload.is_ended = true);
        state.uploads.keys().next().cloned().expect("the second clip's upload")
    });
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    running.changed(2);
    assert_ne!(Rig::copy(&second).expect("recorded").object, ended);
    {
        let state = rig.service.now();
        assert!(state.uploads.is_empty(), "the one that ran out was cleared");
        assert_eq!(state.objects.len(), 6, "two clips, each with its picture and its sidecar");
    }
    running.stop();
}

/// Without the recorder's word, and while a game runs, nothing connects by itself: no read of the
/// account, no upload, no clearing. What the user asked for by hand goes on in a game: an upload
/// and a clip that plays.
#[test]
fn net_in_a_game_only_the_users_own_asks_connect() {
    let _watchdog = guard("gate");
    let rig = Rig::signed_in(GB);
    let _video = rig.clip(1, 300_000);
    let running = rig.run(None);
    running.ask(Ask::Opened);
    running.pass(1000);
    assert_eq!(rig.service.now().opened, 0, "no word from the recorder, no connection");
    running.stop();
    let running = rig.run(Some(in_game()));
    running.ask(Ask::Opened);
    running.pass(1000);
    assert_eq!(rig.service.now().opened, 0, "a game runs, no connection");

    let job = running.invoke(UPLOAD_NOW, 1);
    let done = running.done(job);
    assert!(done.is_ok(), "{done:?}");
    running.changed(1);
    assert_eq!(rig.service.now().objects.len(), 3);
    let _played = first_block(&running, 1, 1);
    running.send(&ToAddon::CloseStream { stream: 1 });
    running.stop();
}

/// While a game runs the library is not read again after the upload: the clip the user sent goes
/// up once, not in every round.
#[test]
fn net_in_a_game_a_clip_sent_by_hand_goes_up_once() {
    let _watchdog = guard("once");
    let rig = Rig::signed_in(GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.recorder_says(in_game());
    let _video = rig.clip(1, 300_000);
    let job = running.invoke(UPLOAD_NOW, 1);
    assert!(running.done(job).is_ok());
    running.changed(1);
    running.pass(5);
    assert_eq!(running.page().status.activity, Activity::Waiting, "nothing starts again");
    assert_eq!(rig.service.calls("/store/part/"), 3, "video, picture and sidecar, once each");
    running.stop();
}

/// The user's stop holds in a game too: the clip does not start again by itself.
#[test]
fn net_in_a_game_a_stopped_upload_stays_stopped() {
    let _watchdog = guard("stopped");
    let rig = Rig::signed_in(GB);
    rig.service.set(|state| state.stalls_from = Some(1));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.recorder_says(in_game());
    let video = rig.clip(1, 300_000);
    let job = running.invoke(UPLOAD_NOW, 1);
    assert!(running.done(job).is_ok());
    rig.service.until("the part is on its way", |state| state.stalled > 0);
    let job = running.invoke(STOP_UPLOAD, 1);
    assert!(running.done(job).is_ok());
    rig.service.until("the connections close", |state| state.open == 0);
    // They close before the add-on has taken in that the upload ended.
    running.until(|page| page.status.activity == Activity::Waiting);
    running.pass(5);
    assert_eq!(running.page().status.activity, Activity::Waiting, "it stays stopped");
    assert!(Rig::copy(&video).is_none());
    running.stop();
}

/// A game that starts ends the upload on its way and closes every connection.
#[test]
fn net_a_game_that_starts_closes_every_connection() {
    let _watchdog = guard("a game starts");
    let rig = Rig::signed_in(GB);
    let _video = rig.clip(1, 300_000);
    rig.service.set(|state| state.stalls_from = Some(1));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    rig.service.until("the part is on its way", |state| state.stalled > 0);
    running.recorder_says(in_game());
    // The store answers nothing and no call has a bound: only hanging up closes them.
    rig.service.until("every connection closes", |state| state.open == 0);
    let opened = rig.service.now().opened;
    running.pass(1000);
    assert_eq!(rig.service.now().opened, opened, "nothing connects while the game runs");
    running.stop();
}

/// A signed address on a host the manifest does not name gets no byte.
#[test]
fn net_an_address_on_a_foreign_host_is_not_dialled() {
    let _watchdog = guard("foreign host");
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 300_000);
    rig.service.set(|state| state.foreign = Some("127.0.0.2"));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    let page = running.until(|page| page.status.last_problem.is_some());
    let why = page.status.last_problem.expect("looked for").message;
    assert!(why.contains("not Backspin Cloud's"), "{why}");
    assert!(rig.service.now().signed > 0);
    assert_eq!(rig.service.calls("/store/"), 0);
    assert!(Rig::copy(&video).is_none());
    running.stop();
}

/// One signed address serves every range of a clip until shortly before it runs out, or until the
/// store takes it no more; the service counts them.
#[test]
fn net_a_read_address_is_kept_until_it_runs_out() {
    let _watchdog = guard("addresses");
    let rig = Rig::signed_in(GB);
    let id = "99999999-0000-7000-8000-000000000001".to_owned();
    let bytes: Vec<u8> = (0..=255).cycle().take(4000).collect();
    let (name, etag) = ("clip".to_owned(), "\"e\"".to_owned());
    rig.service
        .set(|state| state.objects.insert(id.clone(), Object { name, bytes: bytes.clone(), etag }));
    let target = CloudTarget::new(rig.ways());
    let remote = RemoteRef { object: id, etag: Some("e".to_owned()) };
    let reads = |times: usize| {
        for from in 0..times {
            let mut into = vec![0; 1000];
            let range = ByteRange { start: from as u64, len: 1000 };
            let read = target.read(&remote, range, &mut into).expect("it reads");
            assert_eq!((read, &into[..]), (1000, &bytes[from..from + 1000]));
        }
        rig.service.calls("/read-url")
    };
    assert_eq!(reads(5), 1, "one address serves every range");
    rig.clock().advance(TimeSpan::from_secs(13 * 60));
    assert_eq!(reads(1), 1);
    rig.clock().advance(TimeSpan::from_secs(61));
    assert_eq!(reads(2), 2, "a new one before the last runs out");
    for (status, asked) in [(403, 3), (401, 4)] {
        rig.service.set(|state| (state.signed_from, state.ran_out) = (state.signed, Some(status)));
        assert_eq!(reads(2), asked, "the store took the last one no more ({status})");
    }
}

/// A part whose address ran out goes up with a new one at the next try, whichever status the
/// store answers: Backblaze B2 says 401, others 403.
#[test]
fn net_a_part_address_that_ran_out_is_asked_for_again() {
    let _watchdog = guard("part addresses");
    let rig = Rig::signed_in(GB);
    let target = CloudTarget::new(rig.ways());
    let bytes = vec![7; 1000];
    for status in [401, 403] {
        let plan = ObjectPlan {
            name: "clip".to_owned(),
            size: ByteSize::from_bytes(1000),
            part_size: ByteSize::from_bytes(5_242_880),
            checksum: false,
        };
        let session = target.begin(&plan, None).expect("it begins");
        let send = || {
            let (md5, mut body) = (Md5::of(&bytes), &bytes[..]);
            target.send(
                &session,
                Piece { number: 1, len: 1000, md5, crc64nvme: None, body: &mut body },
            )
        };
        // The first send keeps the address, which then runs out.
        send().expect("the first address holds");
        rig.service.set(|state| (state.signed_from, state.ran_out) = (state.signed, Some(status)));
        assert_eq!(send().expect_err("it ran out").problem, Problem::Busy, "{status}");
        send().expect("a new address");
    }
}

/// Milliseconds of CPU the waiting add-on may use per second of its clock: the S3 add-on's own
/// budget, 1 % of one core.
const IDLE_CPU_MS: f64 = 10.0;

/// The add-on waits in a game and signed out, each within [`IDLE_CPU_MS`]. nextest runs every
/// test in a process of its own, so the process's time is the add-on's and the test's own.
#[test]
fn process_waiting_uses_almost_no_cpu() {
    let _watchdog = guard("idle cpu");
    let seconds = 300;
    for (what, rig) in [("in a game", Rig::signed_in(GB)), ("signed out", Rig::new(GB))] {
        let _video = rig.clip(1, 1000);
        let running = rig.run(Some(in_game()));
        running.pass(5);
        let before = cpu_time().as_secs_f64();
        running.pass(seconds);
        let per_second = (cpu_time().as_secs_f64() - before) * 1000.0 / f64::from(seconds);
        assert!(per_second < IDLE_CPU_MS, "{what}: {per_second:.2} ms CPU per second");
        running.stop();
    }
}
