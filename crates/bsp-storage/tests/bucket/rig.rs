//! What the bucket's tests share: folders, pipe names, a marker and keys of the test's own, an
//! app and a target that must never be dialled.
//!
//! Nothing here meets the user's recorder, library or keys: the pipes carry the test's process id,
//! the folders are temp folders, and the keys live in the test.
//!
//! No helper waits a time. The storage runs on a clock the test steps (`bsp_storage::pacing`): a
//! test moves it over the minute after a game or a reconnect, and before it says that nothing
//! happened it waits for the storage's rest after the recorder's reports it sent
//! ([`Recorder::reports`]). Every other wait blocks on an event (a pipe's message, a counter's
//! change, the storage's end).

use std::fs::{self, File};
use std::io::Write as _;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use backspin_contract::Blob;
use backspin_contract::op::Fault;
use backspin_contract::storage::{Line, S3, Storage as Said, StorageOp, StorageState};
use bsp_cloud::gate::Connection;
use bsp_cloud::secret::Secret;
use bsp_cloud::settings::{LineMeasurement, TargetCheck};
use bsp_cloud::{LineCounters, TargetId};
use bsp_ipc::storage::message::{FromStorage, Status, ToStorage};
use bsp_ipc::{StorageClient, StorageEvent};
use bsp_model::addon::AddonId;
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::Bitrate;
use bsp_storage::pacing::{Pacing, Steps};
use bsp_storage::storage::{Asked, Before, Ground, Signs, Storage};
use bsp_storage::testing::{FakeWorker, Recorder, STRIP};
use bsp_store::AppPaths;

static NEXT: AtomicU32 = AtomicU32::new(0);
const DAY_MS: i64 = 86_400_000;
/// Why a helper's `expect` cannot fail in a sound test.
const OWN: &str = "the test's own files, pipes and names are sound";
/// The names the add-on gives its keys.
const KEY_ID: &str = "key-id";
const KEY: &str = "key";

/// Where every test's wall clock starts.
pub(crate) const WALL: WallTime = WallTime::from_unix_millis(1_794_500_000_000);

/// A clock the test steps (module doc).
pub(crate) fn steps() -> Arc<Steps> {
    Steps::new(Timestamp::from_hns(1), WALL)
}

/// Steps the clock `seconds` times by a second while the recorder reports, each step waiting for
/// the storage's rest after the report: what the storage does in that time, and nothing that came
/// after it, has happened when it returns.
pub(crate) fn walk(steps: &Steps, recorder: &Recorder, seconds: u32) {
    for _second in 0..seconds {
        steps.advance(TimeSpan::from_secs(1));
        recorder.report();
        steps.wait_rest(recorder.reports());
    }
}

/// Lets the gates of the storage's own uploads open, once the recorder said that no game runs: the
/// minute without a game; the target's route, which a thread of the storage's own finds in real
/// time, the clock standing until its answer, the storage's first, was taken in; then the line's
/// 30 quiet seconds.
pub(crate) fn open_the_gates(steps: &Steps, recorder: &Recorder) {
    steps.wait_rest(recorder.reports());
    walk(steps, recorder, 60);
    steps.wait_answers(1);
    walk(steps, recorder, 30);
}

/// The storage at work, and what it told.
pub(crate) struct Serving {
    storage: Option<Storage>,
    states: Receiver<Option<StorageState>>,
}

impl Serving {
    pub(crate) fn declare(&self, said: Option<Said>) {
        self.storage().declare(said);
    }

    pub(crate) fn secrets_changed(&self) {
        self.storage().secrets_changed();
    }

    fn storage(&self) -> &Storage {
        self.storage.as_ref().expect("it runs until the test ends it")
    }

    /// Asks for `op` as the add-on's page does; what it came to.
    pub(crate) fn ask(&self, op: StorageOp) -> Result<Blob, Fault> {
        let (answer, heard) = mpsc::sync_channel(1);
        let asker = Asked {
            told: Arc::new(|_making| {}),
            stop: Arc::default(),
            answer: Box::new(move |result| answer.send(result).expect(OWN)),
        };
        self.storage().ask(op, asker);
        heard.recv().expect("the storage answers")
    }

    /// The next word on how it goes that is `wanted`; `None` in it once no place is looked after.
    #[track_caller]
    #[expect(clippy::print_stderr, reason = "a test that hangs says what never came")]
    pub(crate) fn until(
        &self,
        wanted: impl Fn(Option<&StorageState>) -> bool,
    ) -> Option<StorageState> {
        eprintln!("waits for: the page at {}", std::panic::Location::caller());
        loop {
            let state = self.states.recv().expect("the storage tells how it goes");
            if wanted(state.as_ref()) {
                return state;
            }
            eprintln!("  not yet: {state:?}");
        }
    }

    /// The next word on how it goes that is `wanted`, while a place is looked after.
    #[track_caller]
    pub(crate) fn page(&self, wanted: impl Fn(&StorageState) -> bool) -> StorageState {
        self.until(|state| state.is_some_and(&wanted)).expect("it was wanted")
    }

    /// Everything it told by now that nobody read.
    pub(crate) fn told(&self) -> Vec<StorageState> {
        self.states.try_iter().flatten().collect()
    }

    /// Ends the storage and waits until it did; everything it told that nobody read.
    pub(crate) fn ends(mut self) -> Vec<Option<StorageState>> {
        self.storage = None;
        self.states.iter().collect()
    }
}

/// The id of clip `number` in this test process: the clip's lock is named by its id and shared by
/// the whole session, so another process's clip of the same number would hold it.
pub(crate) fn clip_id(number: u128) -> ClipId {
    ClipId::from_u128((u128::from(std::process::id()) << 64) | number)
}

/// One test's folders, names and keys (module doc).
pub(crate) struct Rig {
    dir: PathBuf,
    pub(crate) paths: AppPaths,
    pub(crate) recorder_pipe: String,
    pub(crate) app_pipe: String,
    data_pipes: String,
    /// The single-instance marker's name.
    instance: String,
    keys: Arc<Mutex<Option<[String; 2]>>>,
    pub(crate) addon: AddonId,
    pub(crate) target: TargetId,
}

impl Rig {
    pub(crate) fn new(tag: &str) -> Self {
        // The rig's folders go at the test's end: no flush to the disk.
        bsp_model::scratch::declare();
        let unique =
            format!("{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("bsp-storage-bucket-{unique}"));
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        fs::create_dir_all(paths.config_dir()).expect(OWN);
        fs::create_dir_all(paths.local_dir()).expect(OWN);
        Self {
            dir,
            paths,
            recorder_pipe: format!(r"\\.\pipe\Backspin.test.bucket.recorder.{unique}"),
            app_pipe: format!(r"\\.\pipe\Backspin.test.bucket.{unique}"),
            data_pipes: format!("bucket-test-{unique}"),
            instance: format!("test.bucket.{unique}"),
            keys: Arc::default(),
            addon: AddonId::new(bsp_store::packages::name_in_sidecars("s3-storage")).expect(OWN),
            target: TargetId::new("test").expect(OWN),
        }
    }

    /// The user gives keys for the rig's target.
    pub(crate) fn store_keys(&self, access: &str, secret: &str) {
        let keys = Some([access.to_owned(), secret.to_owned()]);
        *self.keys.lock().unwrap_or_else(PoisonError::into_inner) = keys;
    }

    /// What the add-on says with the rig's target at `place`, whose last test said `check`.
    pub(crate) fn cloud(&self, place: S3, check: Option<TargetCheck>) -> Said {
        self.cloud_measured(place, check, None)
    }

    /// The same with the line's speed as it was `measured`.
    pub(crate) fn cloud_measured(
        &self,
        place: S3,
        check: Option<TargetCheck>,
        measured: Option<LineMeasurement>,
    ) -> Said {
        let said = Said { line: Some(Line::default()), ..Said::new("Test", place) };
        let before = Before { name: Some(self.target.clone()), check, measured };
        before.keep(&self.paths, &self.addon, &said.target).expect(OWN);
        said
    }

    fn ground(
        &self,
        (clock, pacing): (Arc<dyn Clock>, Pacing),
        tell: mpsc::Sender<Option<StorageState>>,
    ) -> Ground {
        let keys = Arc::clone(&self.keys);
        let secret = move |name: &str| {
            let keys = keys.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let own = keys.and_then(|[id, key]| match name {
                KEY_ID => Some(id),
                KEY => Some(key),
                _ => None,
            });
            Ok(own.map(Secret::new))
        };
        Ground {
            id: self.addon.clone(),
            paths: self.paths.clone(),
            clock,
            pacing,
            recorder_pipe: self.recorder_pipe.clone(),
            app_pipe: self.app_pipe.clone(),
            data_pipes: self.data_pipes.clone(),
            instance: self.instance.clone(),
            secret: Arc::new(secret),
            signs: Arc::new(NoSigns),
            exporter: Arc::<FakeWorker>::default(),
            film_strip: |_file, _size| Some(STRIP.to_vec()),
            connection: || Ok(Connection { internet: true, metered: false }),
            layers: Arc::new(|_clip, _file, _stop| Ok(false)),
            tell: Arc::new(move |state| {
                let _test_gone = tell.send(state);
            }),
            changed: Arc::new(|_clip| {}),
        }
    }

    fn begin_on(&self, time: (Arc<dyn Clock>, Pacing)) -> Serving {
        let (tell, states) = mpsc::channel();
        let storage = Storage::new(self.ground(time, tell)).expect(OWN);
        Serving { storage: Some(storage), states }
    }

    /// The storage before an add-on said anything, on the clock `steps` (module doc).
    pub(crate) fn begin(&self, steps: &Arc<Steps>) -> Serving {
        let clock = Arc::clone(steps) as Arc<dyn Clock>;
        self.begin_on((clock, Pacing::Stepped(Arc::clone(steps))))
    }

    /// The storage of an add-on that says `said`, on the clock of the product.
    pub(crate) fn serve_in_real_time(&self, said: &Said) -> Serving {
        let serving = self.begin_on((Arc::new(QpcClock), Pacing::real()));
        serving.declare(Some(said.clone()));
        serving
    }

    /// The storage of an add-on that says `said`.
    pub(crate) fn serve(&self, steps: &Arc<Steps>, said: &Said) -> Serving {
        let serving = self.begin(steps);
        serving.declare(Some(said.clone()));
        serving
    }

    /// A clip of `len` bytes in the clips folder, created `age_days` before `now` and last written
    /// a day before it. Returns its video.
    pub(crate) fn clip(
        &self,
        name: &str,
        id: u128,
        len: usize,
        age_days: i64,
        now: WallTime,
    ) -> PathBuf {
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
    pub(crate) fn sidecar(video: &Path) -> Sidecar {
        let json = fs::read(video.with_extension("json")).expect(OWN);
        serde_json::from_slice(&json).expect(OWN)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // It may be gone already; a leftover in the temp folder is no failure.
        let _in_use = fs::remove_dir_all(&self.dir);
    }
}

/// A bucket's keys sign its addresses: it asks nobody.
struct NoSigns;

impl Signs for NoSigns {
    fn call(&self, method: &str, _: Blob, _: SyncSender<Result<Blob, Fault>>) {
        panic!("a bucket asks for no address, but `{method}` was called");
    }

    fn may_reach(&self, _: &str) -> bool {
        false
    }

    fn home(&self) -> String {
        String::new()
    }
}

/// A count other threads raise and a test waits on.
#[derive(Default)]
pub(crate) struct Tally {
    count: Mutex<u32>,
    changed: Condvar,
}

impl Tally {
    pub(crate) fn add(&self) {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.changed.notify_all();
    }

    pub(crate) fn get(&self) -> u32 {
        *self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks until the count reaches `count`.
    pub(crate) fn wait_for(&self, count: u32) {
        let held = self.count.lock().unwrap_or_else(PoisonError::into_inner);
        let held = self.changed.wait_while(held, |held| *held < count);
        drop(held.unwrap_or_else(PoisonError::into_inner));
    }
}

/// A loopback listener that counts the connections it is offered and answers none: a target that
/// must never be dialled.
pub(crate) struct Untouched {
    pub(crate) endpoint: String,
    pub(crate) accepted: Arc<Tally>,
}

impl Untouched {
    pub(crate) fn listen() -> Self {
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

    pub(crate) fn connections(&self) -> u32 {
        self.accepted.get()
    }
}

/// The recorder at the rig's pipe, saying `state`.
pub(crate) fn recorder(rig: &Rig, state: RecorderState) -> Recorder {
    Recorder::start(&rig.recorder_pipe, state, 0)
}

/// The app's end of the storage's pipe.
pub(crate) struct FakeApp {
    client: StorageClient,
    events: Receiver<StorageEvent>,
    jobs: AtomicU64,
}

impl FakeApp {
    /// Connects to the storage once it told how it goes for the first time: by then it serves its
    /// pipe. Asks for the first status.
    pub(crate) fn connect(rig: &Rig, serving: &Serving) -> Self {
        serving.until(|state| state.is_some());
        let (sender, events) = mpsc::channel();
        let client = StorageClient::connect(&rig.app_pipe, move |event| {
            let _test_gone = sender.send(event);
        })
        .expect("the storage serves its pipe");
        let app = Self { client, events, jobs: AtomicU64::new(0) };
        app.send(&ToStorage::QueryStatus);
        app
    }

    pub(crate) fn send(&self, command: &ToStorage) {
        self.client.send(command).expect(OWN);
    }

    /// Has the storage do `action`, on `clip` when given, as a job of its own; the job's number.
    pub(crate) fn invoke(&self, action: &str, clip: Option<ClipId>) -> u64 {
        let job = self.jobs.fetch_add(1, Ordering::Relaxed);
        let clip = clip.map(|clip| clip.to_string());
        self.send(&ToStorage::Invoke { job, action: action.to_owned(), clip });
        job
    }

    /// The next status `wanted` holds for.
    pub(crate) fn status(&self, wanted: impl Fn(&Status) -> bool) -> Status {
        self.message(|message| match message {
            FromStorage::Status(status) => wanted(&status).then_some(status),
            // An action the test invoked ended well; an uploaded clip changed.
            FromStorage::Done { .. } | FromStorage::ClipChanged { .. } => None,
            other => panic!("unexpected message: {other:?}"),
        })
    }

    /// The first message `pick` takes, past every other.
    pub(crate) fn message<T>(&self, pick: impl Fn(FromStorage) -> Option<T>) -> T {
        let mut last = None;
        loop {
            match self.events.recv() {
                Ok(StorageEvent::Notice(message)) => {
                    let seen = format!("{message:?}");
                    if let Some(picked) = pick(message) {
                        return picked;
                    }
                    last = Some(seen);
                }
                closed => panic!("the storage closed its pipe ({closed:?}) after {last:?}"),
            }
        }
    }

    /// The next status that waits for `reason`.
    pub(crate) fn waits_for(&self, reason: &str) -> Status {
        self.status(|status| status.waits_for.as_deref() == Some(reason))
    }

    /// Blocks until the storage closed the pipe.
    pub(crate) fn closed(&self) {
        while let Ok(StorageEvent::Notice(_)) = self.events.recv() {}
    }
}

/// A target at `endpoint` in the bucket `bucket` under `folder`.
pub(crate) fn place(endpoint: &str, bucket: &str, folder: &str) -> S3 {
    S3 {
        endpoint: endpoint.to_owned(),
        bucket: bucket.to_owned(),
        folder: folder.to_owned(),
        key_id: KEY_ID.to_owned(),
        key: KEY.to_owned(),
        ..S3::default()
    }
}

/// A connection test that passed as the test's clock started.
pub(crate) fn checked(stores_crc64nvme: bool) -> TargetCheck {
    TargetCheck { at: WALL, can_delete: true, stores_crc64nvme }
}

/// The interface that routes to this PC's own loopback.
pub(crate) fn loopback() -> u64 {
    let sample = LineCounters::to(Ipv4Addr::LOCALHOST.into()).sample(Timestamp::from_hns(1));
    sample.expect("Windows reads the loopback interface's counters").interface
}

/// The rig's target at `place`, its test passed, over a line that no traffic of the tests' own
/// makes busy and that was measured on the interface the target is reached on, so no measurement is
/// wanted.
pub(crate) fn quiet(rig: &Rig, place: S3) -> Said {
    let measured =
        LineMeasurement { at: WALL, interface: loopback(), upload: Bitrate::from_mbps(100) };
    let mut said = rig.cloud_measured(place, Some(checked(false)), Some(measured));
    said.line = Some(Line { speed: Some(Line::SPEED.1), ..Line::default() });
    said
}
