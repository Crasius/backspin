//! The add-on as it ships, as the S3 add-on's `tests/shipped.rs` holds its own:
//!
//! - **The package**: the `addon.json` beside the program is the manifest the program answers
//!   `Hello` with, the base accepts it, and its program is named as the ship names it.
//! - **The contract's game clause** (unchanged for the share): while the recorder
//!   reports a game, the add-on moves no clip by itself and writes nothing to the share; a
//!   minute after the game ends the due clip goes, is proven by reading it back and is recorded
//!   in its sidecar under this add-on's id, with the video kept on this PC.
//!
//! The program runs in this process (`addon_share::serve`) on a clock the test steps
//! (`bsp_addon_kit::pacing`), with the test's own folders, pipes, marker and key root; the share
//! is a temp folder and the recorder a pipe the test serves. The minutes of the game and after
//! it pass a second of the clock at a time, each step waiting for the add-on's rest after the
//! recorder's report; the clip's copy is read once the add-on said the clip changed. Nothing here
//! meets the user's recorder, library, keys or network.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use addon_share::{Access, Ended, SHARE, Setup, SharePlace, ShareSettings};
use bsp_addon::CONTRACT;
use bsp_addon::manifest::Standing;
use bsp_addon::message::action::UPLOAD_NOW;
use bsp_addon::message::status::Activity;
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_addon_kit::pacing::{Pacing, Steps};
use bsp_cloud::KeyStore;
use bsp_cloud::settings::{AfterUpload, AgeUnit, TargetCheck, UploadAge};
use bsp_i18n::Language;
use bsp_ipc::{AddonClient, AddonEvent, Command, IpcServer, Notice, NoticeSender};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, Sidecar};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::{AppPaths, library, settings_file};

static NEXT: AtomicU32 = AtomicU32::new(0);
/// Why a helper's `expect` cannot fail in a sound test.
const OWN: &str = "the test's own files, pipes and names are sound";
/// A day of the wall clock, in milliseconds.
const DAY: i64 = 86_400_000;

#[test]
fn ship_the_package_is_the_programs_manifest_and_the_base_accepts_it() {
    let shipped = addon_share::manifest();
    assert_eq!(shipped.problem(SHARE), None);
    assert_eq!(shipped.standing(), Standing::Usable);
    assert_eq!(shipped.exe.as_deref(), Some(addon_share::EXE));
    assert_eq!((shipped.contract, shipped.version.as_str()), (CONTRACT, env!("CARGO_PKG_VERSION")));
    assert!(shipped.view(addon_share::SETTINGS_VIEW).is_some());
    assert!(shipped.rules("en").iter().all(|(_, rule)| rule.is_some()), "a rule for each");
    let folder = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir");
    let folder = Path::new(&folder);
    assert_eq!(folder.file_name().and_then(|name| name.to_str()), Some("addon-share"));
}

/// The recorder's pipe, served by the test: it answers `QueryStatus` with the state the test
/// set and sends it to every client when the test changes it.
struct FakeRecorder {
    server: IpcServer,
    state: Arc<Mutex<RecorderState>>,
    /// The reports that reached a client: answers and broadcasts.
    delivered: Arc<AtomicU64>,
    /// One message per question for the status that reached the recorder.
    asked: Receiver<()>,
}

/// The status for `state`. Who sends it holds the lock until it is sent: an answer made before a
/// change and sent after its report would leave the add-on with the older word.
fn status_of(state: &RecorderState) -> Notice {
    Notice::Status {
        state: state.clone(),
        stats: PipelineStats::default(),
        health: Vec::new(),
        version: "test".to_owned(),
        running: Vec::new(),
        switched_off: None,
    }
}

impl FakeRecorder {
    fn start(pipe: &str, state: RecorderState) -> Self {
        let state = Arc::new(Mutex::new(state));
        let delivered = Arc::new(AtomicU64::new(0));
        let sender: Arc<OnceLock<NoticeSender>> = Arc::default();
        let (held, answers, sent) =
            (Arc::clone(&state), Arc::clone(&sender), Arc::clone(&delivered));
        let (ask, asked) = mpsc::channel();
        let server = IpcServer::start(pipe, move |client, command| {
            if matches!(command, Command::QueryStatus) {
                let _test_gone = ask.send(());
                // The sender is set right after the start; a question before that waits for it.
                let answers = answers.wait();
                let held = held.lock().unwrap_or_else(PoisonError::into_inner);
                if answers.send(client, &status_of(&held)).is_ok() {
                    sent.fetch_add(1, Ordering::SeqCst);
                }
            }
        })
        .expect(OWN);
        assert!(sender.set(server.notices().clone()).is_ok());
        Self { server, state, delivered, asked }
    }

    /// Blocks until the add-on on `steps` connected to the recorder's pipe and asked for its
    /// status (it asks as it connects), then reports and waits for the add-on's rest after the
    /// report: from here on the add-on has the recorder's word, so the clock's minute after a
    /// game counts from before the test's walk.
    fn heard(&self, steps: &Steps) {
        self.asked.recv().expect("the add-on connects and asks the recorder");
        self.report();
        steps.wait_rest(self.reports());
    }

    fn set(&self, state: RecorderState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
        self.report();
    }

    /// Reports the state again, as the recorder does once a second while a game runs.
    fn report(&self) {
        let clients = u64::try_from(self.server.notices().clients().len()).expect(OWN);
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.server.broadcast(&status_of(&state)).expect(OWN);
        self.delivered.fetch_add(clients, Ordering::SeqCst);
    }

    /// The reports that reached a client so far, for the add-on's rest.
    fn reports(&self) -> u64 {
        self.delivered.load(Ordering::SeqCst)
    }
}

/// Every file under `folder`, as paths.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(folder) else { return Vec::new() };
    read.flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() { files_in(&path) } else { vec![path] }
        })
        .collect()
}

/// Steps the clock `seconds` times by a second while the recorder reports, waiting for the
/// add-on's rest after each (module doc).
fn walk(steps: &Steps, recorder: &FakeRecorder, seconds: u32) {
    for _ in 0..seconds {
        steps.advance(TimeSpan::from_secs(1));
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
}

/// The id of the rig's clip, this test process's own: the clip's lock is named by it and shared by
/// the whole session.
fn clip_id() -> ClipId {
    ClipId::from_u128(u128::from(std::process::id()) << 64)
}

/// The test's folders, its share and its clip (module doc).
struct Rig {
    unique: String,
    dir: PathBuf,
    paths: AppPaths,
    share: PathBuf,
    clock: Arc<Steps>,
    video: PathBuf,
    bytes: Vec<u8>,
}

impl Rig {
    /// The add-on switched on, its place a tested temp folder, and a week-old clip due by its
    /// age.
    fn new() -> Self {
        let unique = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("bsp-addon-share-{unique}"));
        let _absent = fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        let share = dir.join("nas");
        for folder in [share.as_path(), paths.config_dir(), paths.local_dir()] {
            fs::create_dir_all(folder).expect(OWN);
        }
        let mut base = Settings::default();
        base.addons.set_enabled(AddonId::new(SHARE).expect(OWN), true);
        settings_file::save(&paths, &base).expect(OWN);
        let clock =
            Steps::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_500_000_000));
        let own = ShareSettings {
            upload_after: UploadAge { count: 1, unit: AgeUnit::Days },
            place: Some(SharePlace {
                folder: share.display().to_string(),
                access: Access::Windows,
                after_upload: AfterUpload::Keep,
                last_check: Some(TargetCheck {
                    at: clock.wall_now(),
                    can_delete: true,
                    stores_crc64nvme: true,
                }),
            }),
            ..ShareSettings::default()
        };
        addon_share::save_settings(&paths, &own).expect(OWN);
        let folder = paths.clips_dir().join("Test Game");
        fs::create_dir_all(&folder).expect(OWN);
        let video = folder.join("clip.mp4");
        let bytes: Vec<u8> = (0..300_000_u32).flat_map(u32::to_le_bytes).collect();
        fs::write(&video, &bytes).expect(OWN);
        // Written a day ago by the test's clock: the file settled (`bsp_cloud::plan::SETTLE`).
        let written = u64::try_from(clock.wall_now().as_unix_millis() - DAY).expect(OWN);
        let file = fs::File::options().write(true).open(&video).expect(OWN);
        file.set_modified(UNIX_EPOCH + Duration::from_millis(written)).expect(OWN);
        drop(file);
        let mut sidecar: Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .expect(OWN);
        sidecar.id = clip_id();
        sidecar.created = WallTime::from_unix_millis(clock.wall_now().as_unix_millis() - 7 * DAY);
        library::write_new(&sidecar, &video).expect(OWN);
        Self { unique, dir, paths, share, clock, video, bytes }
    }

    /// The program's setup on the rig's folders, pipes and key root.
    fn setup(&self, recorder_pipe: String, addon_pipe: String) -> Setup {
        let unique = &self.unique;
        Setup {
            paths: self.paths.clone(),
            clock: Arc::clone(&self.clock) as Arc<dyn Clock>,
            recorder_pipe,
            addon_pipe,
            data_pipes: format!("share-test-{unique}"),
            instance: format!("test.share.{unique}"),
            keys: KeyStore::for_tests(&format!("BackspinTest/share/{unique}")),
            pacing: Pacing::Stepped(Arc::clone(&self.clock)),
            system_language: Language::of_tag("en").expect("the app speaks English"),
            in_front: Arc::default(),
            own_process: false,
            has_switch: true,
        }
    }

    /// The share's copy in the clip's sidecar, once there.
    fn copy(&self) -> Option<ClipCopy> {
        let read = library::read_entry(&self.video).expect(OWN);
        read.sidecar.copies.into_iter().find(|copy| copy.addon.as_str() == SHARE)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _in_use = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn net_while_a_game_is_reported_nothing_moves_and_after_it_the_clip_goes_proven() {
    let rig = Rig::new();
    let recorder_pipe = format!(r"\\.\pipe\Backspin.test.share.recorder.{}", rig.unique);
    let addon_pipe = format!(r"\\.\pipe\Backspin.test.share.{}", rig.unique);
    let recorder =
        FakeRecorder::start(&recorder_pipe, RecorderState::Buffering { game: GameId::new("test") });
    let setup = rig.setup(recorder_pipe, addon_pipe.clone());
    let (ended, program) = mpsc::channel();
    std::thread::spawn(move || drop(ended.send(addon_share::serve(setup))));
    // The app's end of the pipe: its pipe stands before its control thread first rests.
    rig.clock.wait_rest(0);
    let (sender, events) = mpsc::channel();
    let app = AddonClient::connect(&addon_pipe, move |event| {
        let _test_gone = sender.send(event);
    })
    .unwrap();
    recorder.heard(&rig.clock);

    // Two clock minutes of a game: nothing on the share.
    walk(&rig.clock, &recorder, 120);
    assert_eq!(files_in(&rig.share), Vec::<PathBuf>::new(), "nothing moves while a game runs");

    // The game ends: once a minute passed without a game the clip goes, proven and recorded.
    recorder.set(RecorderState::WaitingForGame);
    walk(&rig.clock, &recorder, 61);
    let clip = clip_id().to_string();
    loop {
        match events.recv() {
            Ok(AddonEvent::Notice(FromAddon::ClipChanged { clip: changed })) if changed == clip => {
                break;
            }
            Ok(AddonEvent::Notice(_other)) => {}
            other => panic!("the clip was not copied after the game: {other:?}"),
        }
    }
    let copy = rig.copy().expect("the copy is recorded in the sidecar");
    assert!(copy.stands_for_video, "the copy was proven by reading it back");
    assert!(rig.video.exists(), "the video stays on this PC with Keep");
    let on_share = files_in(&rig.share);
    let held = on_share.iter().find(|path| path.extension().is_some_and(|ext| ext == "mp4"));
    assert_eq!(fs::read(held.expect("the video is on the share")).unwrap(), rig.bytes);
    assert!(
        on_share.iter().all(|path| !path.to_string_lossy().contains(".bsppart")),
        "no temp file stays: {on_share:?}"
    );

    // The app ends the program.
    app.send(&ToAddon::Shutdown).unwrap();
    assert_eq!(program.recv().unwrap().unwrap(), Ended::Stopped);
}

/// The library is not read again while a game runs: a clip the user sends by hand is copied once,
/// not in every round.
#[test]
fn net_in_a_game_a_clip_sent_by_hand_is_copied_once() {
    let rig = Rig::new();
    let recorder_pipe = format!(r"\\.\pipe\Backspin.test.share.recorder.{}", rig.unique);
    let addon_pipe = format!(r"\\.\pipe\Backspin.test.share.{}", rig.unique);
    let recorder =
        FakeRecorder::start(&recorder_pipe, RecorderState::Buffering { game: GameId::new("test") });
    let setup = rig.setup(recorder_pipe, addon_pipe.clone());
    let (ended, program) = mpsc::channel();
    std::thread::spawn(move || drop(ended.send(addon_share::serve(setup))));
    rig.clock.wait_rest(0);
    let (sender, events) = mpsc::channel();
    let app = AddonClient::connect(&addon_pipe, move |event| {
        let _test_gone = sender.send(event);
    })
    .unwrap();
    recorder.heard(&rig.clock);

    let clip = clip_id().to_string();
    let action = UPLOAD_NOW.to_owned();
    app.send(&ToAddon::Invoke { job: 1, action, clip: Some(clip.clone()), choice: None }).unwrap();
    let copied = |event: &AddonEvent| matches!(event, AddonEvent::Notice(FromAddon::ClipChanged { clip: changed }) if *changed == clip);
    while !copied(&events.recv().expect("the clip is copied")) {}
    assert!(rig.copy().is_some());
    walk(&rig.clock, &recorder, 5);
    app.send(&ToAddon::QueryStatus).unwrap();
    app.send(&ToAddon::Shutdown).unwrap();
    assert_eq!(program.recv().unwrap().unwrap(), Ended::Stopped);
    let after: Vec<AddonEvent> = events.try_iter().collect();
    assert_eq!(after.iter().filter(|event| copied(event)).count(), 0, "it was copied again");
    let doing = after.iter().rev().find_map(|event| match event {
        AddonEvent::Notice(FromAddon::Status(status)) => Some(status.activity),
        _ => None,
    });
    assert_eq!(doing, Some(Activity::Waiting), "nothing starts again");
}

/// The app switches its language while a clip waits: the status that stands says its reason in the
/// new one, without a word from the recorder, and in English again after the switch back.
#[test]
fn a_switch_of_the_apps_language_says_the_standing_status_anew() {
    let rig = Rig::new();
    let recorder_pipe = format!(r"\\.\pipe\Backspin.test.share.recorder.{}", rig.unique);
    let addon_pipe = format!(r"\\.\pipe\Backspin.test.share.{}", rig.unique);
    let recorder =
        FakeRecorder::start(&recorder_pipe, RecorderState::Buffering { game: GameId::new("test") });
    let setup = rig.setup(recorder_pipe, addon_pipe.clone());
    let (ended, program) = mpsc::channel();
    std::thread::spawn(move || drop(ended.send(addon_share::serve(setup))));
    rig.clock.wait_rest(0);
    let (sender, events) = mpsc::channel();
    let app = AddonClient::connect(&addon_pipe, move |event| {
        let _test_gone = sender.send(event);
    })
    .unwrap();
    recorder.heard(&rig.clock);

    let until = |reason: &str| {
        loop {
            match events.recv().expect("the add-on runs") {
                AddonEvent::Notice(FromAddon::Status(status))
                    if status.waits_for.as_deref() == Some(reason) =>
                {
                    break;
                }
                AddonEvent::Notice(_other) => {}
                other @ AddonEvent::Disconnected(_) => {
                    panic!("no status says {reason:?}: {other:?}")
                }
            }
        }
    };
    app.send(&ToAddon::QueryStatus).unwrap();
    until("A game is running.");
    app.send(&ToAddon::SetLanguage { tag: "de".to_owned() }).unwrap();
    until("Ein Spiel läuft.");
    app.send(&ToAddon::SetLanguage { tag: "en".to_owned() }).unwrap();
    until("A game is running.");
    app.send(&ToAddon::Shutdown).unwrap();
    assert_eq!(program.recv().unwrap().unwrap(), Ended::Stopped);
}
