//! Uploads and streams: what goes up and how it is resumed, the game gate, the hosts, and that no
//! secret leaves the program.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_cloud::journal::Journal;
use bsp_ipc::storage::message::action::{STOP_UPLOAD, UPLOAD_NOW};
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::stats::RecorderState;
use bsp_model::time::TimeSpan;

use super::page::Stand;
use super::rig::{OWN, Rig, Running, addon_id, clip_id, in_game};
use super::service::{Holds, problem};
use super::sharing::{ORIGINAL, SHARE, share, stop_sharing};
use bsp_storage::testing::{await_files, read_start};

const GB: u64 = 1_000_000_000;
/// The parts the transfers cut (`bsp_cloud::transfer`).
const PART: usize = 16 << 20;

/// Every gate opened: no game for long enough, the account read, the line quiet.
pub fn ready(running: &Running<'_>) {
    running.open_the_gate();
    running.until(|page| matches!(page.stand, Stand::Running { .. }));
    running.quiet_the_line();
}

/// Reads the start of `clip`, 2 MiB or all there is, on stream `stream` as the app's player does.
pub fn first_block(running: &Running<'_>, stream: u32, clip: u128) -> Vec<u8> {
    blocks(running, stream, clip, 1)
}

/// The same for the first `count` times 2 MiB.
pub fn blocks(running: &Running<'_>, stream: u32, clip: u128, count: u64) -> Vec<u8> {
    let clip = clip_id(clip).to_string();
    running.send(&ToStorage::OpenStream { stream, clip, near: false });
    let track = running.message("the clip opens", |message| match message {
        FromStorage::Opened { stream: opened, tracks } if *opened == stream => {
            Some(tracks[0].clone())
        }
        FromStorage::StreamFailed { sentence, .. } => panic!("{sentence}"),
        _ => None,
    });
    let next = || {
        running.message("a part came", |message| match message {
            FromStorage::Held { stream: held, map, .. } if *held == stream => Some(map.clone()),
            FromStorage::StreamState { state, .. } => panic!("{state:?}"),
            _ => None,
        })
    };
    let len = track.len.min(count * (2 << 20));
    read_start((stream, &track), len, |message| running.send(message), next)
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
pub fn files_with(folder: &Path, text: &[u8]) -> Vec<String> {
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
    let _shared = rig.mp4(2, 1);
    rig.service.set(|state| state.can_share = Some(true));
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
    running.send(&ToStorage::CloseStream { stream: 1 });
    // A link's address opens the clip to whoever reads it: the clipboard gets it, no log does.
    assert!(share(&running, &[SHARE, ORIGINAL], 2).contains("veiled-"));
    stop_sharing(&running, 2);

    let page = format!("{:?}", running.page());
    running.stop();
    let log = lines.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(!log.is_empty(), "the log was read");
    let log = String::from_utf8_lossy(&log).into_owned();
    let told = log.lines().find(|line| line.contains("hush-") || line.contains("veiled-"));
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
    rig.service.set(|state| {
        (state.stalls_from, state.stalled) = (Some(2), 0);
        (state.holds, state.held) = (Holds::Parts, 0);
    });
    let journals = rig.paths.addon_dir(&addon_id()).join("uploads");
    fs::create_dir_all(&journals).expect(OWN);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    rig.service.until("the last parts stall", |state| state.stalled >= 2 && state.held == 1);
    // A part that arrives within a second of the journal's last write waits for the next one, which
    // never comes here: so a second passes before the first part is there.
    running.pass(1);
    rig.service.set(|state| state.holds = Holds::Nothing);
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
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 2 * PART + 1000);
    crash(&rig);
    let first: Vec<String> = rig.service.now().uploads.keys().cloned().collect();
    // One that stands still may go over a second connection too.
    let sent = rig.service.now().calls.clone();
    let sent: BTreeSet<_> =
        sent.iter().filter(|call| call.starts_with("PUT /store/part/")).collect();
    assert_eq!((first.len(), sent.len()), (1, 3));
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

/// Regression: an upload that has every part by its journal, whose time ran out and that the store lacks a part
/// of, was taken for one that may be finished later. It held its space until its journal was six days old.
#[test]
fn net_an_ended_upload_that_lacks_a_part_gives_its_space_back() {
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 2 * PART + 1000);
    crash(&rig);
    let journals = rig.paths.addon_dir(&addon_id()).join("uploads");
    for (name, _) in kept(&journals) {
        let mut journal = Journal::load(&journals.join(&name)).expect("a whole journal");
        journal.file_size = journal.bytes_done();
        journal.save(&journals.join(name)).expect(OWN);
    }
    // Nobody goes on with it: the clip is gone.
    for file in [video.with_extension("json"), video] {
        fs::remove_file(file).expect(OWN);
    }
    rig.service.set(|state| {
        state.uploads.values_mut().for_each(|upload| upload.is_ended = true);
        state.once.push(("POST", "/complete", 409, problem("parts-missing")));
    });
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    rig.service.until("the ended upload is given up", |state| state.uploads.is_empty());
    assert!(rig.service.now().once.is_empty(), "it was asked for once more before");
    running.stop();
}

/// Regression: the account was read only without a game. Without the recorder's word and while a
/// game runs the plan is read at once, the clock standing still, and only the automatic upload
/// waits. What the user asks for by hand goes up.
#[test]
fn net_in_a_game_only_the_automatic_upload_waits() {
    let rig = Rig::signed_in(GB);
    let _video = rig.clip(1, 300_000);
    for state in [None, Some(in_game())] {
        let (reads, running) = (rig.service.calls("GET /api/v1/account"), rig.run(state));
        running.until(|page| matches!(page.stand, Stand::Running { .. }));
        rig.service.until("the account is read", |state| {
            state.calls.iter().filter(|call| *call == "GET /api/v1/account").count() > reads
        });
        running.pass(1000);
        assert_eq!(rig.service.calls("/store/"), 0, "no clip goes up by itself");
        running.stop();
    }
    let running = rig.run(Some(in_game()));

    let job = running.invoke(UPLOAD_NOW, 1);
    let done = running.done(job);
    assert!(done.is_ok(), "{done:?}");
    running.changed(1);
    assert_eq!(rig.service.now().objects.len(), 3);
    let _played = first_block(&running, 1, 1);
    running.send(&ToStorage::CloseStream { stream: 1 });
    running.stop();
}

/// While a game runs the library is not read again after the upload: the clip the user sent goes
/// up once, not in every round.
#[test]
fn net_in_a_game_a_clip_sent_by_hand_goes_up_once() {
    let rig = Rig::signed_in(GB);
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.recorder_says(&in_game());
    let _video = rig.clip(1, 300_000);
    let job = running.invoke(UPLOAD_NOW, 1);
    assert!(running.done(job).is_ok());
    running.changed(1);
    running.pass(5);
    assert!(running.page().overview.going.is_empty(), "nothing starts again");
    assert_eq!(rig.service.calls("/store/part/"), 3, "video, picture and sidecar, once each");
    running.stop();
}

/// The user's stop holds in a game too: the clip does not start again by itself.
#[test]
fn net_in_a_game_a_stopped_upload_stays_stopped() {
    let rig = Rig::signed_in(GB);
    rig.service.set(|state| state.stalls_from = Some(1));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.recorder_says(&in_game());
    let video = rig.clip(1, 300_000);
    let job = running.invoke(UPLOAD_NOW, 1);
    assert!(running.done(job).is_ok());
    rig.service.until("the part is on its way", |state| state.stalled > 0);
    let job = running.invoke(STOP_UPLOAD, 1);
    assert!(running.done(job).is_ok());
    rig.service.until("the connections close", |state| state.open == 0);
    // They close before the add-on has taken in that the upload ended.
    running.until(|page| page.overview.going.is_empty());
    running.pass(5);
    assert!(running.page().overview.going.is_empty(), "it stays stopped");
    assert!(Rig::copy(&video).is_none());
    running.stop();
}

/// A game that starts ends the automatic upload on its way and closes its connections.
#[test]
fn net_a_game_that_starts_ends_the_automatic_upload() {
    let rig = Rig::signed_in(GB);
    let _video = rig.clip(1, 300_000);
    rig.service.set(|state| state.stalls_from = Some(1));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    rig.service.until("the part is on its way", |state| state.stalled > 0);
    running.recorder_says(&in_game());
    // The store answers nothing and no call has a bound: only hanging up closes them.
    rig.service.until("every connection closes", |state| state.open == 0);
    let sent = rig.service.calls("/store/");
    running.pass(1000);
    assert_eq!(rig.service.calls("/store/"), sent, "nothing goes up while the game runs");
    running.stop();
}

/// A signed address on a host the manifest does not name gets no byte.
#[test]
fn net_an_address_on_a_foreign_host_is_not_dialled() {
    let rig = Rig::signed_in(GB);
    let video = rig.clip(1, 300_000);
    rig.service.set(|state| state.foreign = Some("127.0.0.2"));
    let running = rig.run(Some(RecorderState::WaitingForGame));
    ready(&running);
    running.pass(130);
    let why = running.message("the problem", |message| match message {
        FromStorage::Status(status) => {
            status.last_problem.as_ref().map(|last| last.message.clone())
        }
        _ => None,
    });
    assert!(why.contains("not Backspin Cloud's"), "{why}");
    assert!(rig.service.now().signed > 0);
    assert_eq!(rig.service.calls("/store/"), 0);
    assert!(Rig::copy(&video).is_none());
    running.stop();
}

/// The add-on that waits, in a game and signed out, is no busy loop: with nothing that wakes it, it
/// looks again after a second at the earliest (`bsp_addon_kit::copies`, its `TICK`).
#[test]
fn process_waiting_sleeps_between_its_looks() {
    for (what, rig) in [("in a game", Rig::signed_in(GB)), ("signed out", Rig::new(GB))] {
        let _video = rig.clip(1, 1000);
        let running = rig.run(Some(in_game()));
        running.pass(5);
        let sleeps = running.sleeps();
        assert!(sleeps.is_none_or(|span| span >= TimeSpan::from_secs(1)), "{what}: {sleeps:?}");
        running.stop();
    }
}
