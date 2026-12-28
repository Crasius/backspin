//! The add-on host against the in-memory add-on and the tests' data pipes. What they hold:
//! discovery lists every package and starts only a usable one; the handshake refuses a wrong
//! contract; jobs end with their outcome or with the add-on; a clip only on a copy plays through
//! the add-on, a replaced one fails with the add-on's sentence, a killed add-on fails the player
//! and never hangs it; a clip whose add-on is missing says so. `views` hosts a view through
//! memory and through the real section; `child` runs a real add-on program, the test binary
//! itself started as a child that serves the control and data pipes; `e2e` runs the wired app
//! with the S3 add-on's own program against a local S3 server.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use bsp_addon::message::action::REMOVE_FROM_PC;
use bsp_addon::message::slot;
use bsp_addon::message::{FromAddon, Outcome, ToAddon, Track};
use bsp_model::addon::{AddonId, AddonSettings};
use bsp_model::clip::ClipCopy;
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, ManualClock, TimeSpan, Timestamp, WallTime};
use bsp_store::AppPaths;
use bsp_store::addons::Discovered;
use bsp_store::library::ClipEntry;
use egui::{Painter, Rect};
use serde_json::Value;
use ui_player::{ClipSource, Env, Picture, Player, PlayerState, Sound, Surface};
use ui_theme::test_support::wait::{Wake, Wakes};

use super::Addons;
use super::fake::{self, FakeDial, Serve};
use super::link::{LinkState, Note};
use super::stream::PipeState;
use crate::app::walkthrough::clips::Clip;

mod child;
mod clipboard;
mod e2e;
mod e2e_measure;
mod two_tracks;
mod two_tracks_measure;
mod views;

const ID: &str = "cloud-s3";

/// A temp folder for one test's clips, removed at its end.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("bsp-app-addons-{name}-{}", std::process::id()));
        let _absent = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }

    fn paths(&self) -> AppPaths {
        AppPaths::new(self.0.join("config"), self.0.join("local"), self.0.join("clips"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _left_behind = std::fs::remove_dir_all(&self.0);
    }
}

fn found(id: &str, contract: u32) -> Discovered {
    let mut manifest = fake::manifest(id);
    manifest.contract = contract;
    Discovered { folder: PathBuf::from(format!(r"C:\nowhere\addons\{id}")), manifest: Ok(manifest) }
}

fn switched_on(id: &str) -> AddonSettings {
    let mut switches = AddonSettings::default();
    switches.set_enabled(AddonId::new(id).unwrap(), true);
    switches
}

thread_local! {
    /// What wakes this test: its links, its in-memory add-on's sends and its players. Each test
    /// runs on a thread of its own, so each has its own.
    static WAKES: Wakes = Wakes::new();
}

/// A wake into this test's [`WAKES`].
fn wake() -> Wake {
    WAKES.with(Wakes::wake)
}

/// A clock that stands: no wait of a test ends because time passed.
fn standing_clock() -> Arc<dyn Clock> {
    Arc::new(ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1)))
}

fn host(found: Vec<Discovered>, dial: Arc<FakeDial>) -> Addons {
    host_on(found, dial, standing_clock())
}

fn host_on(found: Vec<Discovered>, dial: Arc<FakeDial>, clock: Arc<dyn Clock>) -> Addons {
    dial.set_wake(wake());
    Addons::new(found, dial, wake(), clock)
}

/// Waits for `done`, which another thread brings about and wakes this test for ([`WAKES`]); `what`
/// names it for the reader.
fn until(_what: &str, mut done: impl FnMut() -> bool) {
    WAKES.with(|wakes| {
        loop {
            wakes.drain();
            if done() {
                return;
            }
            wakes.next();
        }
    });
}

fn ready(addons: &Addons, id: &str) {
    until("the link to be ready", || {
        addons.link(id).is_some_and(|link| link.state() == LinkState::Ready)
    });
}

/// A copy of `entry`'s video on add-on `id` that stands for it and plays.
fn copied(entry: &ClipEntry, id: &str) -> ClipEntry {
    let mut entry = entry.clone();
    entry.sidecar.copies = vec![ClipCopy {
        addon: AddonId::new(id).unwrap(),
        label: "Backblaze B2 · backspin".to_owned(),
        target: "b2".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: WallTime::from_unix_millis(1_794_500_000_000),
        stands_for_video: true,
        plays: true,
        detail: Value::Null,
    }];
    entry
}

#[test]
fn an_addon_with_a_wrong_contract_is_listed_and_never_started() {
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let mut addons = host(vec![found("upcoming", bsp_addon::CONTRACT + 1)], Arc::clone(&dial));
    addons.follow(&switched_on("upcoming"));
    assert_eq!(addons.listed().len(), 1, "listed with its reason on the add-ons page");
    assert!(!addons.usable(&switched_on("upcoming")).contains("upcoming"));
    assert!(addons.link("upcoming").is_none());
    assert_eq!(dial.dials.load(Ordering::SeqCst), 0, "never dialled, so never started");

    // Its manifest is right but its answer is not: the link refuses and stays down.
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT + 7));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    let link = Arc::clone(addons.link(ID).unwrap());
    until("the refusal", || matches!(link.state(), LinkState::Refused(_)));
    assert!(link.send(&ToAddon::QueryStatus).is_err(), "nothing but Hello was sent");
    link.redial();
    assert_eq!(dial.dials.load(Ordering::SeqCst), 1, "a refused add-on is not dialled again");
    assert!(matches!(dial.sent().as_slice(), [ToAddon::Hello { .. }]));
}

#[test]
fn a_job_ends_with_its_outcome_or_with_the_addon_and_a_switch_off_shuts_it_down() {
    let dial = FakeDial::new(Arc::new(|message| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::Invoke { job: 1, .. } => vec![
            FromAddon::Started { job: 1 },
            FromAddon::Done {
                job: 1,
                outcome: Outcome::Changed,
                sentence: Some("Done".to_owned()),
                copies: None,
            },
            FromAddon::ClipChanged { clip: "07".to_owned() },
        ],
        ToAddon::Invoke { job, .. } => vec![FromAddon::Progress {
            job: *job,
            progress: bsp_addon::message::Progress { done: 3, total: 9 },
            step: None,
        }],
        _ => Vec::new(),
    }));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    let ctx = egui::Context::default();
    assert!(addons.start(ID, REMOVE_FROM_PC, None, None).is_err(), "not switched on");
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    assert_eq!(addons.start(ID, REMOVE_FROM_PC, Some("07".to_owned()), None), Ok(1));
    let notes = addons.poll(&ctx);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(matches!(&notes[0], Note::Finished { job: 1, result: Ok((Outcome::Changed, _)), .. }));
    assert_eq!(notes[1], Note::Changed("07".to_owned()));

    // A job in flight fails when the add-on ends; the next request dials again.
    assert_eq!(addons.start(ID, REMOVE_FROM_PC, Some("08".to_owned()), None), Ok(2));
    assert_eq!(
        addons.live("08").and_then(|on| on.slot.progress).map(|p| (p.done, p.total)),
        Some((3, 9))
    );
    dial.kill();
    let notes = addons.poll(&ctx);
    assert!(matches!(&notes[..], [Note::Finished { job: 2, result: Err(_), .. }]), "{notes:?}");
    assert!(addons.live("08").is_none());
    addons.link(ID).unwrap().redial();
    ready(&addons, ID);
    assert_eq!(dial.dials.load(Ordering::SeqCst), 2);

    addons.follow(&AddonSettings::default());
    until("the shutdown", || dial.sent().last() == Some(&ToAddon::Shutdown));
    assert!(addons.link(ID).is_none());
}

/// A surface that takes the pictures and draws nothing.
#[derive(Default)]
struct NoSurface {
    has_picture: bool,
}

impl Surface for NoSurface {
    fn show(&mut self, _painter: &Painter, _rect: Rect, upload: Option<Picture>) {
        self.has_picture |= upload.is_some();
    }
    fn release(&mut self, _painter: &Painter) {
        self.has_picture = false;
    }
    fn release_again(&mut self, _painter: &Painter) {}
    fn has_picture(&self) -> bool {
        self.has_picture
    }
}

/// A player without sound and without a window, and what its decode thread made of `clip`.
fn play(clip: ClipSource) -> (Player, PlayerState) {
    let env = Env { clock: standing_clock(), sound: Sound::Off, wake: wake() };
    let mut player = Player::with_surface(env, Box::<NoSurface>::default());
    player.open_source(clip);
    until("the clip to open", || {
        player.update();
        player.state() != PlayerState::Loading
    });
    let state = player.state();
    (player, state)
}

/// The in-memory add-on that serves `video` on two pipes per stream, or fails a stream with the
/// sentence `replaced` holds.
fn serving(video: &Path, replaced: Arc<Mutex<Option<String>>>) -> Arc<FakeDial> {
    let bytes: Arc<[u8]> = std::fs::read(video).unwrap().into();
    FakeDial::new(Arc::new(move |message| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::OpenStream { stream, .. } => {
            if let Some(sentence) = replaced.lock().unwrap().clone() {
                return vec![FromAddon::StreamFailed { stream: *stream, sentence, retry: false }];
            }
            let pipes = vec![fake::pipe_name("now"), fake::pipe_name("ahead")];
            for pipe in &pipes {
                fake::serve_track(pipe, Arc::clone(&bytes), Serve::Blocks);
            }
            let len = u64::try_from(bytes.len()).unwrap();
            let track = Track { len, identity: "\"etag\"".to_owned(), pipes, layout_pipe: None };
            vec![FromAddon::Opened { stream: *stream, tracks: vec![track] }]
        }
        _ => Vec::new(),
    }))
}

/// Regression: the Viewer fetched a cloud clip twice, once for the player and once for its strip.
/// The strip reads the player's stream: one `OpenStream`, and no strip beside a game or after the
/// clip closed.
#[test]
fn the_strip_of_a_clip_only_on_a_copy_reads_the_players_stream_and_opens_no_second() {
    use std::sync::atomic::AtomicBool;

    use super::stream::strip::Viewed;

    let temp = Temp::new("one-stream");
    let entry = copied(&Clip::new(1).real().write(&temp.paths()), ID);
    let dial = serving(&entry.video_path, Arc::new(Mutex::new(None)));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    let game = Arc::new(AtomicBool::new(true));
    let viewed = Arc::new(Viewed::new(Some(addons.streamer()), entry.clone(), Arc::clone(&game)));
    assert!(viewed.strip(4, 90).is_err(), "a game may run");
    game.store(false, Ordering::Relaxed);

    // The strip job starts before the clip is open and waits for the player's stream.
    let job = {
        let viewed = Arc::clone(&viewed);
        std::thread::spawn(move || viewed.strip(4, 90))
    };
    let prepared = viewed.open().unwrap();
    let (player, state) = play(prepared.clip);
    assert_eq!(state, PlayerState::Ready);
    let cells = job.join().unwrap().unwrap();
    assert_eq!(cells.len(), 4);
    assert!(cells.iter().all(|cell| cell.height == 90));
    let opens =
        dial.sent().iter().filter(|sent| matches!(sent, ToAddon::OpenStream { .. })).count();
    assert_eq!(opens, 1, "the player and the strip share one stream");
    assert_eq!(prepared.stream.state(), PipeState::Ready, "the player's stream still reads");

    drop(player);
    prepared.stream.close();
    assert!(viewed.strip(4, 90).is_err(), "the clip was closed");

    // A preview's stream says so on the open message, the Viewer's does not.
    let preview = addons.streamer().open_near(&entry).unwrap();
    preview.stream.close();
    let nears = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::OpenStream { near, .. } => Some(near),
        _ => None,
    });
    assert_eq!(nears.collect::<Vec<_>>(), [false, true]);
}

/// The strip of a clip only on a copy waits until the add-on holds the whole clip: its map pipe
/// says half first, and the strip reads only after the map that says all.
#[test]
fn a_strip_waits_until_the_addon_holds_the_whole_clip() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use bsp_ipc::held::HeldMap;

    use super::stream::strip::Viewed;

    let temp = Temp::new("strip-held");
    let entry = copied(&Clip::new(1).real().write(&temp.paths()), ID);
    let bytes: Arc<[u8]> = std::fs::read(&entry.video_path).unwrap().into();
    let len = u64::try_from(bytes.len()).unwrap();
    let (asked, asks) = mpsc::channel();
    let (maps, answers) = mpsc::channel::<HeldMap>();
    let answers = Arc::new(Mutex::new(Some(answers)));
    let dial = FakeDial::new(Arc::new(move |message| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest(ID)),
        }],
        ToAddon::OpenStream { stream, .. } => {
            let pipes = ["now", "ahead", "held"].map(fake::pipe_name).to_vec();
            for pipe in &pipes[..2] {
                fake::serve_track(pipe, Arc::clone(&bytes), Serve::Blocks);
            }
            fake::serve_maps(&pipes[2], asked.clone(), answers.lock().unwrap().take().unwrap());
            let track = Track { len, identity: "\"etag\"".to_owned(), pipes, layout_pipe: None };
            vec![FromAddon::Opened { stream: *stream, tracks: vec![track] }]
        }
        _ => Vec::new(),
    }));
    let clock = ManualClock::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1));
    let clip = found(ID, bsp_addon::CONTRACT);
    let mut addons = host_on(vec![clip], Arc::clone(&dial), Arc::new(clock.clone()));
    addons.follow(&switched_on(ID));
    let game = Arc::new(AtomicBool::new(false));
    let viewed = Arc::new(Viewed::new(Some(addons.streamer()), entry, game));
    let prepared = viewed.open().unwrap();
    let is_whole = Arc::new(AtomicBool::new(false));
    let job = {
        let (viewed, is_whole) = (Arc::clone(&viewed), Arc::clone(&is_whole));
        std::thread::spawn(move || {
            let cells = viewed.strip(4, 90);
            (is_whole.load(Ordering::SeqCst), cells)
        })
    };
    let map = |version, bits| HeldMap { version, len, piece: len.div_ceil(2), bits: vec![bits] };
    assert_eq!(asks.recv(), Ok(0), "the app holds no map yet");
    // The watcher's rest after this ask is over once it has the answer.
    clock.advance(TimeSpan::from_secs(1));
    maps.send(map(1, 0b01)).unwrap();
    assert_eq!(asks.recv(), Ok(1), "it took the half and asks for the next");
    is_whole.store(true, Ordering::SeqCst);
    maps.send(map(2, 0b11)).unwrap();
    let (was_whole, cells) = job.join().unwrap();
    assert_eq!(cells.unwrap().len(), 4);
    assert!(was_whole, "no picture was read while the add-on held half");
    prepared.stream.close();
}

/// Replaces the flaky `app::cloud` test of the in-process stream (it left with `app/cloud/`): the
/// same clip plays through the add-on's pipes, deterministically.
#[test]
fn a_clip_only_on_a_copy_plays_through_its_addon_and_a_replaced_one_fails_with_its_message() {
    let temp = Temp::new("plays");
    let entry = copied(&Clip::new(1).real().write(&temp.paths()), ID);
    let replaced = Arc::new(Mutex::new(None));
    let dial = serving(&entry.video_path, Arc::clone(&replaced));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    let streamer = addons.streamer();

    let prepared = streamer.open(&entry).unwrap();
    let (player, state) = play(prepared.clip);
    assert_eq!(state, PlayerState::Ready, "the first frame is decoded");
    assert_eq!(player.clip().unwrap().width, 320);
    assert_eq!(prepared.stream.state(), PipeState::Ready);
    assert!(prepared.stream.tracks()[0].stats().fetched >= 1);
    drop(player);
    prepared.stream.close();
    assert!(dial.sent().iter().any(|sent| matches!(sent, ToAddon::CloseStream { .. })));

    // The add-on ends while a clip is open: the player fails, it never hangs.
    let prepared = streamer.open(&entry).unwrap();
    dial.kill();
    assert_eq!(prepared.stream.state(), PipeState::Lost);
    let (_, state) = play(prepared.clip);
    assert!(matches!(state, PlayerState::Failed(_)), "{state:?}");

    // The object was replaced: the add-on says why, and nothing opens.
    *replaced.lock().unwrap() = Some("The clip in Backblaze B2 was replaced.".to_owned());
    let failed = streamer.open(&entry).err().unwrap();
    assert_eq!(failed.said(), "The clip in Backblaze B2 was replaced.");
}

/// Regression: the storage refused every read of a cloud clip (HTTP 403), and the picture said only
/// "The connection to the copy was lost." The add-on's own sentence for a stream it lost reaches
/// the stage; a stream that went without a word keeps ours.
#[test]
fn a_stream_its_addon_lost_says_the_addons_reason() {
    use bsp_addon::message::StreamState;
    use ui_editor::{Fare, RemoteStream as _};

    use super::ui::{LOST, Streaming};

    let temp = Temp::new("lost-why");
    let entry = copied(&Clip::new(1).real().write(&temp.paths()), ID);
    let dial = serving(&entry.video_path, Arc::new(Mutex::new(None)));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    let streamer = addons.streamer();

    let prepared = streamer.open(&entry).unwrap();
    let opened = dial.sent().into_iter().find_map(|sent| match sent {
        ToAddon::OpenStream { stream, .. } => Some(stream),
        _ => None,
    });
    let refused =
        "The cloud storage refused the access. Test the connection in the Cloud settings.";
    let lost = StreamState::Lost { sentence: refused.to_owned() };
    dial.push(FromAddon::StreamState { stream: opened.unwrap(), state: lost });
    let stream = Streaming::new(prepared.stream);
    until("the add-on's word", || matches!(stream.fare(), Fare::Lost(_)));
    assert_eq!(stream.fare(), Fare::Lost(refused.into()));
    Box::new(stream).close();

    let prepared = streamer.open(&entry).unwrap();
    dial.kill();
    let stream = Streaming::new(prepared.stream);
    assert_eq!(stream.fare(), Fare::Lost(LOST.into()), "an add-on that went gave no reason");
}

/// Regression: a copy whose add-on was removed from the product (its id names no add-on found here)
/// says the add-on is not installed and never names the bare id, both where the card asks whether a
/// copy serves it and where the player opens it.
#[test]
fn a_copy_of_a_removed_addon_says_its_addon_is_not_installed() {
    let temp = Temp::new("removed-addon");
    let written = Clip::new(2).real().write(&temp.paths());
    let mut entry = copied(&written, "gone-site");
    entry.sidecar.copies[0].label = "Video site".to_owned();
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    let said = "Only on Video site · its add-on isn't installed";
    assert_eq!(addons.serves(&entry).err().unwrap().said(), said);
    assert_eq!(addons.streamer().open(&entry).err().unwrap().said(), said);
    assert!(!said.contains("gone-site"));
    assert_eq!(dial.dials.load(Ordering::SeqCst), 0, "nothing dialled");
}

/// The walkthrough of a clip whose add-on is missing: what needs the add-on says so, and nothing
/// dials.
#[test]
fn a_clip_whose_addon_is_missing_says_which_addon_it_needs_and_dials_nothing() {
    let temp = Temp::new("missing");
    let written = Clip::new(2).real().write(&temp.paths());
    let entry = copied(&written, ID);
    std::fs::remove_file(&entry.video_path).unwrap();
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));

    // Installed but switched off: its name.
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&AddonSettings::default());
    let failed = addons.streamer().open(&entry).err().unwrap();
    assert_eq!(failed.said(), "Only on Backblaze B2 · backspin · needs the add-on Cloud S3");
    assert_eq!(addons.start(ID, REMOVE_FROM_PC, Some(entry.id.to_string()), None).ok(), None);
    assert_eq!(dial.dials.load(Ordering::SeqCst), 0, "nothing dialled, nothing deleted remotely");
}

/// What an add-on pushes is what the frame reads, without a pipe; a cancel goes to the add-on.
#[test]
fn a_kill_that_names_nobody_in_the_list_is_left_out() {
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    let person = |name: &str| slot::Portrait { file: "gone.png".into(), words: name.to_owned() };
    let kill = |killer, victim| slot::FeedKill {
        marker: "kill".to_owned(),
        at: 10,
        run: 0,
        killer,
        victim,
        assists: vec![1, 77],
    };
    let clip = ClipId::from_u128(9);
    let slot = bsp_addon::message::ClipSlot {
        feed: Some(Arc::new(slot::Feed {
            people: vec![person("Twitch"), person("Ashe")],
            kills: vec![kill(Some(0), 1), kill(Some(9), 1), kill(None, 200), kill(None, 0)],
        })),
        ..bsp_addon::message::ClipSlot::upload(
            clip.to_string(),
            slot::Phase::Done,
            String::new(),
            slot::Tone::Neutral,
        )
    };
    dial.push(FromAddon::Slots(vec![slot]));
    let ctx = egui::Context::default();
    let told: Vec<_> = super::ui::feed(&ctx, &addons, clip)
        .into_iter()
        .map(|told| {
            (told.kill.killer.map(|one| one.name), told.kill.victim.name, told.kill.assists.len())
        })
        .collect();
    let twitch = || "Twitch".to_owned();
    assert_eq!(told, [(Some(twitch()), "Ashe".to_owned(), 1), (None, twitch(), 1)]);
    assert!(super::ui::feed(&ctx, &addons, ClipId::from_u128(8)).is_empty());
}

#[test]
fn the_status_and_the_slots_an_addon_pushes_are_read_from_memory() {
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    let status = bsp_addon::message::Status {
        activity: bsp_addon::message::status::Activity::Waiting,
        waits_for: Some("A game is running.".to_owned()),
        ..Default::default()
    };
    dial.push(FromAddon::Status(status.clone()));
    let slot = bsp_addon::message::ClipSlot {
        clip: "09".to_owned(),
        badge: Some("Uploading".to_owned()),
        line: None,
        progress: None,
        phase: None,
        rate: None,
        portrait: None,
        group: None,
        feed: None,
    };
    dial.push(FromAddon::Slots(vec![slot.clone()]));
    assert_eq!(addons.status(ID), Some(status));
    assert_eq!(addons.live("09").map(|on| on.slot), Some(slot));
    assert_eq!(addons.live("10"), None);
    addons.cancel(ID, 4);
    assert_eq!(dial.sent().last(), Some(&ToAddon::Cancel { job: 4 }));
}

#[test]
fn a_sections_token_is_128_random_bits() {
    let first = super::platform::random_token().unwrap();
    let second = super::platform::random_token().unwrap();
    assert_eq!(first.len(), 32);
    assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(first, second);
}

/// No limit on the selection, and no ask per clip. A menu on a selection of 5000 clips is one ask
/// under one number, sent in parts of `MAX_ASKED` clips, and the offer of every clip is kept, also
/// of clip 4800, the only one away. An offer of an older ask, or of a clip the ask did not name, is
/// dropped.
#[test]
fn a_menu_asks_about_every_selected_clip_at_once_and_keeps_every_offer() {
    use bsp_addon::message::ClipOffer;
    use bsp_addon::message::action::{Action, BRING_BACK, Does, MAX_ASKED};
    use bsp_model::ids::ClipId;

    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    let clips: Vec<String> = (1..=5000_u128).map(|n| ClipId::from_u128(n).to_string()).collect();
    addons.ask_offers(&clips[..10], None);
    addons.ask_offers(&clips, None);
    let asks: Vec<(u64, usize)> = dial
        .sent()
        .into_iter()
        .filter_map(|sent| match sent {
            ToAddon::ClipActions { ask, clips, .. } => Some((ask, clips.len())),
            _ => None,
        })
        .collect();
    assert_eq!(asks, [(1, 10), (2, MAX_ASKED), (2, 5000 - MAX_ASKED)], "one ask a menu");
    assert!(addons.is_waiting());

    let back = Action {
        id: BRING_BACK.to_owned(),
        label: "Bring back to this PC".to_owned(),
        icon: None,
        disabled: None,
        does: Does::Runs,
    };
    let offer = |clip: &String, away: bool| ClipOffer {
        clip: clip.clone(),
        actions: if away { vec![back.clone()] } else { Vec::new() },
    };
    dial.push(FromAddon::Actions { ask: 1, offers: vec![offer(&clips[0], true)] });
    let stranger = ClipId::from_u128(9999).to_string();
    let answer = clips.iter().enumerate().map(|(at, clip)| offer(clip, at == 4799));
    let offers = answer.chain([offer(&stranger, true)]).collect();
    dial.push(FromAddon::Actions { ask: 2, offers });
    until("every offer", || !addons.is_waiting());
    assert_eq!(addons.offer(ID, &clips[4799], BRING_BACK), Some(back));
    assert!(addons.answered(ID, &clips[0]) && addons.offers(&clips[0]).is_empty(), "not ask 1's");
    assert!(clips.iter().all(|clip| addons.answered(ID, clip)), "every clip's offer is kept");
    assert!(!addons.answered(ID, &stranger), "a clip the ask did not name");
}

/// The pictures of a match cross once, with one of its clips: every clip's group has them.
#[test]
fn a_groups_pictures_reach_every_clip_of_it() {
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    let item = slot::Portrait { file: "3026.png".into(), words: "Guardian Angel".to_owned() };
    let slot = |clip: u128, group: &str, pictures| {
        let group = slot::Group {
            id: group.to_owned(),
            at: 0,
            title: "Talon 23/14/13".to_owned(),
            result: None,
            details: "ARAM: Mayhem, 19 min".to_owned(),
            pictures,
        };
        let clip = ClipId::from_u128(clip).to_string();
        let done = (slot::Phase::Done, slot::Tone::Neutral);
        bsp_addon::message::ClipSlot {
            group: Some(group),
            ..bsp_addon::message::ClipSlot::upload(clip, done.0, String::new(), done.1)
        }
    };
    let slots =
        vec![slot(1, "a", Vec::new()), slot(2, "a", vec![vec![item]]), slot(3, "b", Vec::new())];
    dial.push(FromAddon::Slots(slots));
    let groups = addons.groups();
    let pictures = |clip| groups[&ClipId::from_u128(clip)].pictures.clone();
    assert_eq!(pictures(1), [[("3026.png".into(), "Guardian Angel".to_owned())]]);
    assert_eq!(pictures(2), pictures(1));
    assert!(pictures(3).is_empty(), "another match");
}

/// A slot with only a line says what a clip is, not what runs on it: a job on the clip shows.
#[test]
fn a_line_that_only_describes_a_clip_hides_no_upload() {
    let dial = FakeDial::new(fake::welcome(bsp_addon::CONTRACT));
    let mut addons = host(vec![found(ID, bsp_addon::CONTRACT)], Arc::clone(&dial));
    addons.follow(&switched_on(ID));
    ready(&addons, ID);
    let line = bsp_addon::message::slot::SlotLine {
        text: "Ahri 5/1/7, Victory".to_owned(),
        tone: bsp_addon::message::slot::Tone::Neutral,
    };
    let slot = bsp_addon::message::ClipSlot {
        clip: "09".to_owned(),
        badge: None,
        line: Some(line),
        progress: None,
        phase: None,
        rate: None,
        portrait: None,
        group: None,
        feed: None,
    };
    dial.push(FromAddon::Slots(vec![slot.clone()]));
    assert_eq!(addons.live("09").map(|on| on.slot), Some(slot));
    let progress = bsp_addon::message::Progress { done: 3, total: 9 };
    dial.push(FromAddon::Status(bsp_addon::message::Status {
        in_flight: Some(bsp_addon::message::status::InFlight {
            clip: "09".to_owned(),
            done: progress.done,
            total: progress.total,
        }),
        ..Default::default()
    }));
    assert_eq!(addons.live("09").and_then(|on| on.slot.progress), Some(progress));
}
