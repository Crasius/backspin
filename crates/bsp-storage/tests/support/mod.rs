//! The PC of a test: folders, a library with one clip, the recorder, the engine, and the app at
//! its pipe.

pub(crate) mod service;

use std::cell::Cell;
use std::convert::Infallible;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use backspin_contract::Blob;
use backspin_contract::op::Fault;
use backspin_contract::storage::{StorageOp, StorageState};
use bsp_cloud::limit::Limits;
use bsp_cloud::wait::StopSignal;
use bsp_ipc::storage::message::{FromStorage, Outcome, ToStorage};
use bsp_ipc::{StorageClient, StorageEvent};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipCopy, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_storage::pacing::{Pacing, Steps};
use bsp_storage::storage::{Alive, Asked, Ground, Signs, Start, Storage};
pub(crate) use bsp_storage::testing::{FakeWorker, Recorder, STRIP, Work, await_files, in_game};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::{AppPaths, library};

static NEXT: AtomicU32 = AtomicU32::new(0);
/// Why a helper's `expect` cannot fail in a sound test.
pub(crate) const OWN: &str = "the test's own files, pipes and names are sound";
/// A day of the wall clock, in milliseconds.
const DAY: i64 = 86_400_000;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Starts = Box<dyn Fn(&Arc<Steps>, Sender<(Start, StorageState)>, &Alive) -> Storage>;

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
    /// Whose word the last state was that [`Self::until`] took.
    pub(crate) speaks: Cell<Option<Start>>,
    states: Receiver<(Start, StorageState)>,
    /// Starts the storage on a clock and with what hears its states.
    starts: Starts,
    /// The storages' threads have it, and the other end hears that all of them are over.
    alive: Option<Alive>,
    gone: Receiver<Infallible>,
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
        let (video, bytes) = clip_in(&paths, id, now, write);
        let worker = Arc::<FakeWorker>::default();
        let recorder_pipe = format!(r"\\.\pipe\Backspin.test.storage.recorder.{unique}");
        let recorder = Recorder::start(&recorder_pipe, in_game(), 0);
        let pipe = format!(r"\\.\pipe\Backspin.test.storage.{unique}");
        let addon = AddonId::new(bsp_store::packages::name_in_sidecars(addon)).expect(OWN);
        let (id_of, app_pipe, exporter) = (addon.clone(), pipe.clone(), Arc::clone(&worker));
        let starts: Starts = Box::new(move |clock, tell, alive| {
            let ground = Ground {
                id: id_of.clone(),
                title: Arc::new(|| "Storage".to_owned()),
                paths: paths.clone(),
                library: Catalogue::of(&paths),
                clock: Arc::clone(clock) as Arc<dyn Clock>,
                pacing: Pacing::Stepped(Arc::clone(clock)),
                recorder_pipe: recorder_pipe.clone(),
                app_pipe: app_pipe.clone(),
                instance: format!("test.storage.{unique}"),
                secret: Arc::new(|_name| Ok(None)),
                signs: Arc::clone(&signs),
                exporter: Arc::clone(&exporter) as _,
                film_strip: |_file, _size| Some(STRIP.to_vec()),
                limits: Limits::default(),
                connection: bsp_cloud::connection,
                layers: Arc::new(|_clip, file, _stop| {
                    std::fs::write(file, b"layers").unwrap();
                    Ok(true)
                }),
                board: Arc::default(),
                tell: Arc::new(move |start, state| {
                    let _test_gone = tell.send((start, state.unwrap_or_default()));
                }),
                changed: Arc::new(|_clip| {}),
                alive: Alive::clone(alive),
            };
            Storage::new(ground).expect(OWN)
        });
        let ((tell, states), (alive, gone)) = (mpsc::channel(), mpsc::channel());
        let storage = Some(starts(&clock, tell, &alive));
        Self {
            dir,
            video,
            bytes,
            id,
            clock,
            recorder,
            worker,
            storage,
            speaks: Cell::default(),
            states,
            starts,
            alive: Some(alive),
            gone,
            pipe,
            addon,
        }
    }

    /// Backspin ends, whatever is on its way, and starts again a moment later.
    pub(crate) fn restart(&mut self) {
        self.storage = None;
        self.recorder.begin_anew();
        self.clock = Steps::new(self.clock.now(), self.clock.wall_now());
        let (tell, states) = mpsc::channel();
        self.states = states;
        let alive = self.alive.as_ref().expect(OWN);
        self.storage = Some((self.starts)(&self.clock, tell, alive));
    }

    /// Waits until the journal of the clip's upload names a part: the store has one a moment
    /// before.
    pub(crate) fn until_journaled(&self) {
        let folder = self.dir.join("local").join("addons").join(self.addon.as_str());
        let folder = folder.join("uploads");
        let journal = folder.join(format!("{}.json", self.id));
        await_files(&folder, || {
            // One that is just being replaced reads as none.
            let journal = fs::read(&journal).unwrap_or_default();
            let journal: serde_json::Value = serde_json::from_slice(&journal).unwrap_or_default();
            journal["parts"].as_array().is_some_and(|parts| !parts.is_empty())
        });
    }

    /// The clip's file is another one now, written a minute after the last.
    pub(crate) fn recut(&mut self, bytes: &[u8]) {
        let before = fs::metadata(&self.video).and_then(|file| file.modified()).expect(OWN);
        fs::write(&self.video, bytes).expect(OWN);
        let file = fs::File::options().write(true).open(&self.video).expect(OWN);
        file.set_modified(before + Duration::from_secs(60)).expect(OWN);
        self.bytes = bytes.to_vec();
    }

    /// The storage ends.
    pub(crate) fn stop(&mut self) {
        self.storage = None;
    }

    pub(crate) fn storage(&self) -> &Storage {
        self.storage.as_ref().expect("the storage runs")
    }

    /// The clip's id as an add-on knows it.
    pub(crate) fn clip(&self) -> backspin_contract::clip::ClipId {
        backspin_contract::clip::ClipId(self.id.as_u128())
    }

    /// Waits for a state that is `right`.
    #[track_caller]
    #[expect(clippy::print_stderr, reason = "a test that hangs says what never came")]
    pub(crate) fn until(&self, right: impl Fn(&StorageState) -> bool) -> StorageState {
        eprintln!("waits for: a state at {}", std::panic::Location::caller());
        let mut last = StorageState::default();
        loop {
            let said = self.states.recv();
            let (start, state) = said
                .unwrap_or_else(|ended| panic!("{ended}; the storage's last word was {last:?}"));
            self.speaks.set(Some(start));
            if right(&state) {
                return state;
            }
            eprintln!("  not yet: {state:?}");
            last = state;
        }
    }

    pub(crate) fn ask(&self, op: StorageOp) -> Result<Blob, Fault> {
        self.ask_until(op, &Arc::default())
    }

    /// The same for somebody who may `stop` it.
    pub(crate) fn ask_until(&self, op: StorageOp, stop: &Arc<StopSignal>) -> Result<Blob, Fault> {
        self.asks(op, stop).recv().expect("the storage answers")
    }

    /// The same, and the answer comes when it does.
    pub(crate) fn asks(
        &self,
        op: StorageOp,
        stop: &Arc<StopSignal>,
    ) -> Receiver<Result<Blob, Fault>> {
        let (answer, heard) = mpsc::sync_channel(1);
        let asker = Asked {
            told: Arc::new(|own| {
                assert!((0.0..=1.0).contains(&own.part) && own.at <= own.of, "{own:?}");
            }),
            stop: Arc::clone(stop),
            answer: Box::new(move |result| answer.send(result).expect(OWN)),
        };
        self.storage().ask(op, asker);
        heard
    }

    /// The app at the storage's pipe, and what it hears.
    pub(crate) fn app(&self) -> (StorageClient, Receiver<StorageEvent>) {
        let (sender, events) = mpsc::channel();
        let app = StorageClient::connect(&self.pipe, move |event| {
            let _test_gone = sender.send(event);
        });
        (app.expect("the app reaches the storage"), events)
    }

    /// The app has `action` done with the clip, from its menu. What is paced beside a game follows
    /// the clock, which goes on by a second with each word of the job's progress.
    pub(crate) fn app_does(&self, action: &str) -> Result<Outcome, String> {
        let (app, events) = self.app();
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
        self.alive = None;
        // A test that fails says that, and not what it left.
        if std::thread::panicking() {
            let _in_use = fs::remove_dir_all(&self.dir);
            return;
        }
        // What was at its place when the storage ended goes on for a moment.
        let _nobody = self.gone.recv();
        let gone = fs::remove_dir_all(&self.dir);
        gone.expect("the test ended everything that has a file of its folder open");
    }
}

fn clip_in(
    paths: &AppPaths,
    id: ClipId,
    now: i64,
    write: impl FnOnce(&Path),
) -> (PathBuf, Vec<u8>) {
    let folder = paths.clips_dir().join("Test Game");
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
    library::write_new(&Catalogue::of(paths), &sidecar, &video).expect(OWN);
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
