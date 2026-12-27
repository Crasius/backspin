//! What the uploader's process tests share: folders, pipe names, a marker and a key root of
//! the test's own, a fake recorder, a fake app and a target that must never be dialled.
//!
//! Nothing here meets the user's recorder, library or keys: the pipes carry the test's
//! process id, the folders are temp folders, and the key store's root is the test's.
//!
//! No helper waits a time. The add-on runs on a clock the test steps
//! (`bsp_addon_kit::pacing`): a test moves it over the minute after a game or a reconnect, and
//! before it says that nothing happened it waits for the add-on's rest after the recorder's
//! reports it sent ([`FakeRecorder::reports`]). Every other wait blocks on an event (a pipe's
//! message, a counter's change, the uploader's end).

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use addon_cloud_s3::{Ended, Setup};
use bsp_addon::message::{FromAddon, Status, ToAddon};
use bsp_addon_kit::pacing::{Pacing, Steps};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{
    AfterUpload, CloudSettings, CloudTarget, LineMeasurement, S3Target, TargetCheck, TargetKind,
};
use bsp_cloud::{KeyStore, TargetId, files};
use bsp_i18n::Language;
use bsp_ipc::{AddonClient, AddonEvent, Command, IpcServer, Notice, NoticeSender};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_store::{AppPaths, settings_file};

static NEXT: AtomicU32 = AtomicU32::new(0);
const DAY_MS: i64 = 86_400_000;
/// Why a helper's `expect` cannot fail in a sound test.
const OWN: &str = "the test's own files, pipes and names are sound";

/// The add-on's clock as the test steps it, in this process ([`Steps`]) or in the add-on's
/// program as a child (`shipped.rs`): a step of the clock, and the wait for the add-on's rest
/// after the recorder's `reports` and every step (`bsp_addon_kit::pacing`, The round barrier).
pub trait Stepper {
    fn advance(&self, span: TimeSpan);
    fn wait_rest(&self, reports: u64);
    /// The same after `answers` answers of the add-on's own threads.
    fn wait_answers(&self, answers: u64);
}

impl Stepper for Steps {
    fn advance(&self, span: TimeSpan) {
        Steps::advance(self, span);
    }

    fn wait_rest(&self, reports: u64) {
        Steps::wait_rest(self, reports);
    }

    fn wait_answers(&self, answers: u64) {
        Steps::wait_answers(self, answers);
    }
}

impl Stepper for Arc<Steps> {
    fn advance(&self, span: TimeSpan) {
        Steps::advance(self, span);
    }

    fn wait_rest(&self, reports: u64) {
        Steps::wait_rest(self, reports);
    }

    fn wait_answers(&self, answers: u64) {
        Steps::wait_answers(self, answers);
    }
}

/// Where every test's wall clock starts.
pub const WALL: WallTime = WallTime::from_unix_millis(1_794_500_000_000);

/// A clock the test steps (module doc).
pub fn steps() -> Arc<Steps> {
    Steps::new(Timestamp::from_hns(1), WALL)
}

/// Steps the clock `seconds` times by a second while the recorder reports, each step waiting
/// for the add-on's rest after the report: what the add-on does in that time, and nothing that
/// came after it, has happened when it returns.
pub fn walk(steps: &impl Stepper, recorder: &FakeRecorder, seconds: u32) {
    for _second in 0..seconds {
        steps.advance(TimeSpan::from_secs(1));
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
}

/// Lets the gates of the add-on's own uploads open, once the recorder said that no
/// game runs: the minute without a game; the target's route, which a thread of the uploader's own
/// finds in real time, the clock standing until its answer, the uploader's first, was taken in;
/// then the line's 30 quiet seconds.
pub fn open_the_gates(steps: &impl Stepper, recorder: &FakeRecorder) {
    steps.wait_rest(recorder.reports());
    walk(steps, recorder, 60);
    steps.wait_answers(1);
    walk(steps, recorder, 30);
}

/// The uploader running on a thread of its own, and its end.
pub struct Serving {
    done: Receiver<io::Result<Ended>>,
}

impl Serving {
    /// How the uploader ended, once it did.
    pub fn ended(self) -> Ended {
        self.done.recv().expect("the uploader's thread does not panic").expect(OWN)
    }
}

/// The id of clip `number` in this test process: the clip's lock is named by its id and shared by
/// the whole session, so another process's clip of the same number would hold it.
pub fn clip_id(number: u128) -> ClipId {
    ClipId::from_u128(u128::from(std::process::id()) << 64 | number)
}

/// One test's folders, names and keys (module doc).
pub struct Rig {
    dir: PathBuf,
    pub paths: AppPaths,
    pub recorder_pipe: String,
    pub addon_pipe: String,
    /// The add-on id the rig's data pipes are named by.
    pub data_pipes: String,
    /// The single-instance marker's name.
    pub instance: String,
    /// The root of the test's own entries in the key store (`KeyStore::for_tests`).
    pub key_root: String,
    pub target: TargetId,
}

impl Rig {
    pub fn new(tag: &str) -> Self {
        // The rig's folders go at the test's end: no flush to the disk.
        bsp_model::scratch::declare();
        let unique =
            format!("{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("bsp-addon-cloud-s3-{unique}"));
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        fs::create_dir_all(paths.config_dir()).expect(OWN);
        fs::create_dir_all(paths.local_dir()).expect(OWN);
        Self {
            dir,
            paths,
            recorder_pipe: format!(r"\\.\pipe\Backspin.test.uploader.recorder.{unique}"),
            addon_pipe: format!(r"\\.\pipe\Backspin.test.uploader.{unique}"),
            data_pipes: format!(
                "s3-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ),
            instance: format!("test.uploader.{unique}"),
            key_root: format!("BackspinTest/uploader/{unique}"),
            target: TargetId::new("test").expect(OWN),
        }
    }

    /// The test's own key store.
    pub fn keys(&self) -> KeyStore {
        KeyStore::for_tests(&self.key_root)
    }

    /// Puts keys for the rig's target into the test's key store.
    pub fn store_keys(&self, access: &str, secret: &str) {
        let keys = S3Keys::new(access.to_owned(), secret.to_owned()).expect(OWN);
        self.keys().store(&self.target, &keys).expect(OWN);
    }

    /// The add-on's settings with the rig's target at `place`.
    pub fn cloud(&self, place: S3Target, check: Option<TargetCheck>) -> CloudSettings {
        CloudSettings {
            targets: vec![CloudTarget {
                id: self.target.clone(),
                name: "Test".to_owned(),
                kind: TargetKind::S3(place),
                after_upload: AfterUpload::Keep,
                last_check: check,
            }],
            ..CloudSettings::default()
        }
    }

    /// Switches the add-on on in the base's settings and saves its own settings `cloud`.
    pub fn save(&self, cloud: &CloudSettings) {
        let mut settings = Settings::default();
        settings.addons.set_enabled(AddonId::cloud_s3(), true);
        settings_file::save(&self.paths, &settings).expect(OWN);
        files::save_settings(&self.paths, cloud).expect(OWN);
    }

    /// The line's measurement the add-on's settings file holds now.
    pub fn measured(&self) -> Option<LineMeasurement> {
        files::load_settings(&self.paths).settings.network.measured
    }

    pub fn setup(&self, clock: Arc<dyn Clock>, pacing: Pacing) -> Setup {
        Setup {
            paths: self.paths.clone(),
            clock,
            recorder_pipe: self.recorder_pipe.clone(),
            addon_pipe: self.addon_pipe.clone(),
            data_pipes: self.data_pipes.clone(),
            instance: self.instance.clone(),
            keys: self.keys(),
            pacing,
            system_language: Language::of_tag("en").expect(OWN),
            own_process: false,
        }
    }

    /// Runs the uploader on a thread of its own on `clock`, paced by `pacing`.
    pub fn serve_on(&self, clock: Arc<dyn Clock>, pacing: Pacing) -> Serving {
        let setup = self.setup(clock, pacing);
        let (sender, done) = mpsc::channel();
        std::thread::spawn(move || {
            let _test_gone = sender.send(addon_cloud_s3::serve(setup));
        });
        Serving { done }
    }

    /// Runs the uploader on the clock `steps` (module doc).
    pub fn serve(&self, steps: &Arc<Steps>) -> Serving {
        let clock: Arc<dyn Clock> = Arc::clone(steps) as Arc<dyn Clock>;
        self.serve_on(clock, Pacing::Stepped(Arc::clone(steps)))
    }

    /// [`Rig::setup`] on the clock `steps`.
    pub fn stepped_setup(&self, steps: &Arc<Steps>) -> Setup {
        self.setup(Arc::clone(steps) as Arc<dyn Clock>, Pacing::Stepped(Arc::clone(steps)))
    }

    /// A clip of `len` bytes in the clips folder, created `age_days` before `now` and last
    /// written a day before it. Returns its video.
    pub fn clip(&self, name: &str, id: u128, len: usize, age_days: i64, now: WallTime) -> PathBuf {
        let folder = self.paths.clips_dir().join("Test Game");
        fs::create_dir_all(&folder).expect(OWN);
        let video = folder.join(format!("{name}.mp4"));
        let mut file = File::create(&video).expect(OWN);
        let mut state = 0x9E37_79B9_7F4A_7C15_u64 ^ u64::try_from(id).expect(OWN);
        let mut left = len;
        let mut block = vec![0_u8; 1 << 16];
        while left > 0 {
            for chunk in block.as_chunks_mut::<8>().0 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                *chunk = state.to_le_bytes();
            }
            let take = left.min(block.len());
            file.write_all(block.get(..take).expect(OWN)).expect(OWN);
            left -= take;
        }
        let written = u64::try_from(now.as_unix_millis() - DAY_MS).expect(OWN);
        file.set_modified(UNIX_EPOCH + Duration::from_millis(written)).expect(OWN);
        drop(file);
        let mut sidecar: Sidecar = serde_json::from_str(
            r#"{"version":3,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .expect(OWN);
        sidecar.id = clip_id(id);
        sidecar.kind = ClipKind::Auto;
        sidecar.created = WallTime::from_unix_millis(now.as_unix_millis() - age_days * DAY_MS);
        let json = serde_json::to_vec(&sidecar).expect(OWN);
        fs::write(video.with_extension("json"), json).expect(OWN);
        video
    }

    /// The sidecar of the clip at `video` as it is on the disk now.
    pub fn sidecar(video: &Path) -> Sidecar {
        let json = fs::read(video.with_extension("json")).expect(OWN);
        serde_json::from_slice(&json).expect(OWN)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // Both may be gone already; a leftover in the temp folder is no failure.
        let _missing = self.keys().forget(&self.target);
        let _in_use = fs::remove_dir_all(&self.dir);
    }
}

/// A count other threads raise and a test waits on.
#[derive(Default)]
pub struct Tally {
    count: Mutex<u32>,
    changed: Condvar,
}

impl Tally {
    pub fn add(&self) {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.changed.notify_all();
    }

    pub fn get(&self) -> u32 {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until the count reaches `count`.
    pub fn wait_for(&self, count: u32) {
        let held = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let held = self.changed.wait_while(held, |held| *held < count);
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }
}

/// A loopback listener that counts the connections it is offered and answers none: a target
/// that must never be dialled.
pub struct Untouched {
    pub endpoint: String,
    pub accepted: Arc<Tally>,
}

impl Untouched {
    pub fn listen() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect(OWN);
        let endpoint = format!("http://127.0.0.1:{}", listener.local_addr().expect(OWN).port());
        let accepted = Arc::new(Tally::default());
        let counted = Arc::clone(&accepted);
        std::thread::spawn(move || {
            for _stream in listener.incoming() {
                counted.add();
            }
        });
        Self { endpoint, accepted }
    }

    pub fn connections(&self) -> u32 {
        self.accepted.get()
    }
}

/// The recorder's pipe, served by the test: it answers `QueryStatus` with the state the test
/// set and sends it to every client when the test changes it, as the recorder does.
pub struct FakeRecorder {
    server: IpcServer,
    state: Arc<Mutex<RecorderState>>,
    queries: Arc<Tally>,
    /// The reports that reached a client: answers and broadcasts (module doc).
    delivered: Arc<AtomicU64>,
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
    pub fn start(pipe: &str, state: RecorderState) -> Self {
        let state = Arc::new(Mutex::new(state));
        let queries = Arc::new(Tally::default());
        let delivered = Arc::new(AtomicU64::new(0));
        let sender: Arc<OnceLock<NoticeSender>> = Arc::default();
        let (held, asked, answers, sent) =
            (Arc::clone(&state), Arc::clone(&queries), Arc::clone(&sender), Arc::clone(&delivered));
        let server = IpcServer::start(pipe, move |client, command| {
            if matches!(command, Command::QueryStatus) {
                asked.add();
                // The sender is set right after the start; a question before that waits for it.
                let answers = answers.wait();
                let held = held.lock().unwrap_or_else(PoisonError::into_inner);
                if answers.send(client, &status_of(&held)).is_ok() {
                    sent.fetch_add(1, Ordering::SeqCst);
                }
            }
        })
        .expect(OWN);
        assert!(sender.set(server.notices().clone()).is_ok(), "set once");
        Self { server, state, queries, delivered }
    }

    /// Blocks until the add-on on `steps` connected to the recorder's pipe and asked for its
    /// status (it asks as it connects), then reports and waits for the add-on's rest after the
    /// report: from here on the add-on has the recorder's word, so the clock's minute after a
    /// game counts from before the test's walk.
    pub fn heard(&self, steps: &impl Stepper) {
        self.asked();
        self.report();
        steps.wait_rest(self.reports());
    }

    /// Blocks until the add-on asked for the status, which it does in its first round: by then
    /// it serves its own pipe. For an add-on on a clock of real time, which says nothing when
    /// it rests; one on a clock the test steps has [`FakeRecorder::heard`].
    pub fn asked(&self) {
        // An add-on that found no keys or no session never connects (`bsp_cloud`'s credential
        // store, One call at a time).
        self.queries.wait_for(1);
    }

    /// Changes the state and reports it, as the recorder does on a change.
    pub fn set(&self, state: RecorderState) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
        self.report();
    }

    /// Reports the state again: the recorder's status once a second while a game runs.
    pub fn report(&self) {
        let clients = u64::try_from(self.server.notices().clients().len()).expect(OWN);
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.server.broadcast(&status_of(&state)).expect(OWN);
        self.delivered.fetch_add(clients, Ordering::SeqCst);
    }

    /// The reports that reached a client so far, for the add-on's rest (module doc).
    pub fn reports(&self) -> u64 {
        self.delivered.load(Ordering::SeqCst)
    }

    /// How often a client asked for the status.
    pub fn queries(&self) -> u32 {
        self.queries.get()
    }
}

/// The app's end of the add-on's pipe.
pub struct FakeApp {
    client: AddonClient,
    events: Receiver<AddonEvent>,
    jobs: AtomicU64,
}

impl FakeApp {
    /// Connects to the uploader on `steps` once it serves its pipe: its pipe stands before
    /// its control thread first rests. Asks for the first status.
    pub fn connect(pipe: &str, steps: &impl Stepper) -> Self {
        steps.wait_rest(0);
        Self::connect_now(pipe)
    }

    /// Connects to a pipe that is served now, and asks for the first status.
    pub fn connect_now(pipe: &str) -> Self {
        let (sender, events) = mpsc::channel();
        let client = AddonClient::connect(pipe, move |event| {
            let _test_gone = sender.send(event);
        })
        .expect("the uploader serves its pipe");
        let app = Self { client, events, jobs: AtomicU64::new(0) };
        app.send(&ToAddon::QueryStatus);
        app
    }

    pub fn send(&self, command: &ToAddon) {
        self.client.send(command).expect(OWN);
    }

    /// Runs the add-on's action `action`, on `clip` when given, as a job of its own; the job's
    /// number.
    pub fn invoke(&self, action: &str, clip: Option<ClipId>) -> u64 {
        let job = self.jobs.fetch_add(1, Ordering::Relaxed);
        let clip = clip.map(|clip| clip.to_string());
        self.send(&ToAddon::Invoke { job, action: action.to_owned(), clip, choice: None });
        job
    }

    /// The next status `wanted` holds for.
    #[expect(clippy::panic, reason = "a test helper that fails its test with what it saw")]
    pub fn status(&self, wanted: impl Fn(&Status) -> bool) -> Status {
        self.message(|message| match message {
            FromAddon::Status(status) => wanted(&status).then_some(status),
            // An action the test invoked ended well; an uploaded clip changed.
            FromAddon::Done { .. } | FromAddon::ClipChanged { .. } => None,
            other => panic!("unexpected message: {other:?}"),
        })
    }

    /// The first message `pick` takes, past every other.
    #[expect(clippy::panic, reason = "a test helper that fails its test with what it saw")]
    pub fn message<T>(&self, pick: impl Fn(FromAddon) -> Option<T>) -> T {
        let mut last = None;
        loop {
            match self.events.recv() {
                Ok(AddonEvent::Notice(message)) => {
                    let seen = format!("{message:?}");
                    if let Some(picked) = pick(message) {
                        return picked;
                    }
                    last = Some(seen);
                }
                closed => panic!("the add-on closed its pipe ({closed:?}) after {last:?}"),
            }
        }
    }

    /// The next status that waits for `reason`.
    pub fn waits_for(&self, reason: &str) -> Status {
        self.status(|status| status.waits_for.as_deref() == Some(reason))
    }
}

/// A target at `endpoint` in the bucket `bucket` under `prefix`.
pub fn place(endpoint: &str, bucket: &str, prefix: &str) -> S3Target {
    S3Target {
        endpoint: endpoint.to_owned(),
        bucket: bucket.to_owned(),
        prefix: prefix.to_owned(),
        ..S3Target::default()
    }
}

/// A connection test that passed as the test's clock started.
pub fn checked(stores_crc64nvme: bool) -> TargetCheck {
    TargetCheck { at: WALL, can_delete: true, stores_crc64nvme }
}
