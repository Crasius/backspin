//! The PC of a test: folders, a library with one clip, the recorder, the engine, and the app at
//! its pipe.

pub(crate) mod platform;
pub(crate) mod service;
pub(crate) mod worker;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use backspin_contract::Blob;
use backspin_contract::op::Fault;
use backspin_contract::storage::{StorageOp, StorageState};
use bsp_cloud::wait::StopSignal;
use bsp_ipc::storage::message::{FromStorage, Outcome, ToStorage};
use bsp_ipc::{Command, IpcServer, Notice, NoticeSender, StorageClient, StorageEvent};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, Sidecar};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_storage::pacing::{Pacing, Steps};
use bsp_storage::storage::{Asked, Ground, Signs, Storage};
use bsp_store::{AppPaths, library};

use self::worker::{FakeWorker, STRIP};

static NEXT: AtomicU32 = AtomicU32::new(0);
/// Why a helper's `expect` cannot fail in a sound test.
pub(crate) const OWN: &str = "the test's own files, pipes and names are sound";
/// A day of the wall clock, in milliseconds.
const DAY: i64 = 86_400_000;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The recorder's pipe, served by the test.
pub(crate) struct Recorder {
    server: IpcServer,
    state: Arc<Mutex<RecorderState>>,
    /// The reports that reached a client.
    delivered: Arc<AtomicU64>,
    asked: Receiver<()>,
}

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

impl Recorder {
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
                let answers = answers.wait();
                // Held until it is sent: an older word never follows a newer report.
                let held = lock(&held);
                if answers.send(client, &status_of(&held)).is_ok() {
                    sent.fetch_add(1, Ordering::SeqCst);
                }
            }
        })
        .expect(OWN);
        assert!(sender.set(server.notices().clone()).is_ok());
        Self { server, state, delivered, asked }
    }

    /// Waits until the storage has the recorder's word.
    pub(crate) fn heard(&self, steps: &Steps) {
        self.asked.recv().expect("the storage asks the recorder");
        self.report();
        steps.wait_rest(self.delivered.load(Ordering::SeqCst));
    }

    fn report(&self) {
        let clients = u64::try_from(self.server.notices().clients().len()).expect(OWN);
        let state = lock(&self.state);
        self.server.broadcast(&status_of(&state)).expect(OWN);
        self.delivered.fetch_add(clients, Ordering::SeqCst);
    }

    /// Reports `state` once a second of the clock, as the recorder does.
    pub(crate) fn walk(&self, steps: &Steps, state: &RecorderState, seconds: u32) {
        lock(&self.state).clone_from(state);
        self.report();
        for _ in 0..seconds {
            steps.advance(TimeSpan::from_secs(1));
            self.report();
            steps.wait_rest(self.delivered.load(Ordering::SeqCst));
        }
    }
}

pub(crate) fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
}

type Starts = Box<dyn Fn(&Arc<Steps>, Sender<StorageState>) -> Storage>;

/// The PC (module doc). A game runs at first.
pub(crate) struct Rig {
    pub(crate) dir: PathBuf,
    /// The clip: of a week ago, its file written yesterday.
    pub(crate) video: PathBuf,
    pub(crate) bytes: Vec<u8>,
    id: ClipId,
    pub(crate) clock: Arc<Steps>,
    pub(crate) recorder: Recorder,
    /// The recorder's program, as far as a link needs it.
    pub(crate) worker: Arc<FakeWorker>,
    storage: Option<Storage>,
    states: Receiver<StorageState>,
    /// Starts the storage on a clock and with what hears its states.
    starts: Starts,
    pipe: String,
    addon: AddonId,
}

impl Rig {
    pub(crate) fn new(addon: &str, signs: Arc<dyn Signs>) -> Self {
        let bytes: Vec<u8> = (0..300_000_u32).flat_map(u32::to_le_bytes).collect();
        Self::with(addon, signs, |video| fs::write(video, &bytes).expect(OWN))
    }

    /// One whose clip's file `write` makes.
    pub(crate) fn with(addon: &str, signs: Arc<dyn Signs>, write: impl FnOnce(&Path)) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let unique = format!("{}-{number}", std::process::id());
        let dir = std::env::temp_dir().join(format!("bsp-storage-{unique}"));
        let _absent = fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        for folder in [&dir.join("nas"), paths.config_dir(), paths.local_dir()] {
            fs::create_dir_all(folder).expect(OWN);
        }
        let clock =
            Steps::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_500_000_000));
        // A clip's lock is named by its id and shared by the whole session.
        let id = ClipId::from_u128((u128::from(std::process::id()) << 64) | u128::from(number));
        let now = clock.wall_now().as_unix_millis();
        let (video, bytes) = clip_in(paths.clips_dir(), id, now, write);
        let worker = Arc::<FakeWorker>::default();
        let recorder_pipe = format!(r"\\.\pipe\Backspin.test.storage.recorder.{unique}");
        let recorder = Recorder::start(&recorder_pipe, in_game());
        let pipe = format!(r"\\.\pipe\Backspin.test.storage.{unique}");
        let addon = AddonId::new(bsp_store::packages::name_in_sidecars(addon)).expect(OWN);
        let (id_of, app_pipe, exporter) = (addon.clone(), pipe.clone(), Arc::clone(&worker));
        let starts = Box::new(move |clock: &Arc<Steps>, tell: Sender<StorageState>| {
            let ground = Ground {
                id: id_of.clone(),
                paths: paths.clone(),
                clock: Arc::clone(clock) as Arc<dyn Clock>,
                pacing: Pacing::Stepped(Arc::clone(clock)),
                recorder_pipe: recorder_pipe.clone(),
                app_pipe: app_pipe.clone(),
                data_pipes: format!("storage-test-{unique}"),
                instance: format!("test.storage.{unique}"),
                secret: Arc::new(|_name| Ok(None)),
                signs: Arc::clone(&signs),
                exporter: Arc::clone(&exporter) as _,
                film_strip: |_file, _size| Some(STRIP.to_vec()),
                layers: Arc::new(|_clip, file, _stop| {
                    std::fs::write(file, b"layers").unwrap();
                    Ok(true)
                }),
                tell: Arc::new(move |state| {
                    let _test_gone = tell.send(state.unwrap_or_default());
                }),
                changed: Arc::new(|_clip| {}),
            };
            Storage::new(ground).expect(OWN)
        });
        let (tell, states) = mpsc::channel();
        let storage = Some(starts(&clock, tell));
        Self {
            dir,
            video,
            bytes,
            id,
            clock,
            recorder,
            worker,
            storage,
            states,
            starts,
            pipe,
            addon,
        }
    }

    /// Backspin ends, whatever is on its way, and starts again a moment later.
    pub(crate) fn restart(&mut self) {
        self.storage = None;
        while self.recorder.asked.try_recv().is_ok() {}
        self.recorder.delivered.store(0, Ordering::SeqCst);
        self.clock = Steps::new(self.clock.now(), self.clock.wall_now());
        let (tell, states) = mpsc::channel();
        self.states = states;
        self.storage = Some((self.starts)(&self.clock, tell));
    }

    /// Waits until the journal of the clip's upload names a part: the store has one a moment
    /// before.
    pub(crate) fn until_journaled(&self) {
        let folder = self.dir.join("local").join("addons").join(self.addon.as_str());
        let folder = folder.join("uploads");
        let journal = folder.join(format!("{}.json", self.id));
        platform::await_files(&folder, || {
            // One that is just being replaced reads as none.
            let journal = fs::read(&journal).unwrap_or_default();
            let journal: serde_json::Value = serde_json::from_slice(&journal).unwrap_or_default();
            journal["parts"].as_array().is_some_and(|parts| !parts.is_empty())
        });
    }

    pub(crate) fn storage(&self) -> &Storage {
        self.storage.as_ref().expect("the storage runs")
    }

    /// The clip's id as an add-on knows it.
    pub(crate) fn clip(&self) -> backspin_contract::clip::ClipId {
        backspin_contract::clip::ClipId(self.id.as_u128())
    }

    /// Waits for a state that is `right`.
    pub(crate) fn until(&self, right: impl Fn(&StorageState) -> bool) -> StorageState {
        let mut last = StorageState::default();
        loop {
            let state = self.states.recv();
            let state = state
                .unwrap_or_else(|ended| panic!("{ended}; the storage's last word was {last:?}"));
            if right(&state) {
                return state;
            }
            last = state;
        }
    }

    pub(crate) fn ask(&self, op: StorageOp) -> Result<Blob, Fault> {
        self.ask_until(op, &Arc::default())
    }

    /// The same for somebody who may `stop` it.
    pub(crate) fn ask_until(&self, op: StorageOp, stop: &Arc<StopSignal>) -> Result<Blob, Fault> {
        let (answer, heard) = mpsc::sync_channel(1);
        let asker = Asked {
            told: Arc::new(|own| {
                assert!((0.0..=1.0).contains(&own.part) && own.at <= own.of, "{own:?}");
            }),
            stop: Arc::clone(stop),
            answer: Box::new(move |result| answer.send(result).expect(OWN)),
        };
        self.storage().ask(op, asker);
        heard.recv().expect("the storage answers")
    }

    /// The app has `action` done with the clip, from its menu. What is paced beside a game follows
    /// the clock, which goes on by a second with each word of the job's progress.
    pub(crate) fn app_does(&self, action: &str) -> Result<Outcome, String> {
        let (sender, events) = mpsc::channel();
        let app = StorageClient::connect(&self.pipe, move |event| {
            let _test_gone = sender.send(event);
        })
        .expect("the app reaches the storage");
        let clip = Some(self.id.to_string());
        let action = action.to_owned();
        app.send(&ToStorage::Invoke { job: 1, action, clip }).expect(OWN);
        loop {
            match events.recv().expect("the storage answers") {
                StorageEvent::Notice(FromStorage::Done { job: 1, outcome, .. }) => {
                    return Ok(outcome);
                }
                StorageEvent::Notice(FromStorage::Failed { job: 1, sentence }) => {
                    return Err(sentence);
                }
                StorageEvent::Notice(FromStorage::Progress { .. }) => {
                    self.clock.advance(TimeSpan::from_secs(1));
                }
                StorageEvent::Notice(_other) => {}
                other @ StorageEvent::Disconnected(_) => panic!("no answer: {other:?}"),
            }
        }
    }

    pub(crate) fn copy(&self) -> Option<ClipCopy> {
        // The sidecar alone: the video may lie elsewhere only.
        let sidecar = fs::read(self.video.with_extension("json")).expect(OWN);
        let sidecar: Sidecar = serde_json::from_slice(&sidecar).expect(OWN);
        sidecar.copies.into_iter().find(|copy| copy.addon == self.addon)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.storage = None;
        let _in_use = fs::remove_dir_all(&self.dir);
    }
}

fn clip_in(clips: &Path, id: ClipId, now: i64, write: impl FnOnce(&Path)) -> (PathBuf, Vec<u8>) {
    let folder = clips.join("Test Game");
    fs::create_dir_all(&folder).expect(OWN);
    let video = folder.join("clip.mp4");
    write(&video);
    let bytes = fs::read(&video).expect(OWN);
    let written = u64::try_from(now - DAY).expect(OWN);
    let file = fs::File::options().write(true).open(&video).expect(OWN);
    file.set_modified(UNIX_EPOCH + Duration::from_millis(written)).expect(OWN);
    let mut sidecar: Sidecar = serde_json::from_str(
        r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
        "created":1,"duration":10000000,"video":{"codec":"av1","width":1,"height":1,
        "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
    )
    .expect(OWN);
    sidecar.id = id;
    sidecar.created = WallTime::from_unix_millis(now - 7 * DAY);
    library::write_new(&sidecar, &video).expect(OWN);
    (video, bytes)
}

/// Every video under `folder`.
pub(crate) fn videos_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(folder) else { return Vec::new() };
    let paths = read.flatten().map(|entry| entry.path());
    paths
        .flat_map(|path| if path.is_dir() { videos_in(&path) } else { vec![path] })
        .filter(|path| path.extension().is_some_and(|ext| ext == "mp4"))
        .collect()
}

/// For a place that signs nothing.
pub(crate) struct NoSigns;

impl Signs for NoSigns {
    fn call(&self, method: &str, _: Blob, _: SyncSender<Result<Blob, Fault>>) {
        panic!("a folder asks for no address, but `{method}` was called");
    }

    fn may_reach(&self, _: &str) -> bool {
        false
    }

    fn home(&self) -> String {
        String::new()
    }
}
