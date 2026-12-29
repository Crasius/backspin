//! What the process tests share: the test's own folders, pipes, marker and key root, a recorder
//! the test speaks for, the app's end of the pipe, the page's two ends and the browser.
//!
//! No helper waits a time. The clock is the test's (`bsp_addon_kit::pacing`); what a thread of the
//! add-on answers in real time is waited for as the answer it is ([`Running::until`]). No wait has
//! a bound.

use std::cell::RefCell;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _, pipe};
use std::marker::PhantomData;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use bsp_addon::message::action::Action;
use bsp_addon::message::{FromAddon, Outcome, ToAddon};
use bsp_addon_kit::copies::mailbox::Post;
use bsp_addon_kit::export::{Exporter, InFront, Worker};
use bsp_addon_kit::pacing::{Pacing, Steps};
use bsp_cloud::gate::Connection;
use bsp_cloud::secret::Secret;
use bsp_cloud::settings::{AgeUnit, LineMeasurement, NetworkLimits, UploadAge};
use bsp_cloud::{CloudCopy, KeyStore, LineCounters};
use bsp_i18n::Language;
use bsp_ipc::{
    AddonClient, AddonEvent, Command, EXPORT_CANCEL, ExportFailure, ExportJob, ExportNotice,
    IpcServer, Notice, NoticeSender, VideoAsk,
};
use bsp_media::test_support::{write_clip, write_full_chroma_clip, write_nal_clip};
use bsp_model::clip::{AudioTrackKind, Sidecar, VideoCodec};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::stats::{PipelineStats, RecorderState};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_store::library::input::input_path;
use bsp_store::{AppPaths, library, settings_file};

use super::service::StandIn;
use crate::addon::{BACKSPIN_CLOUD, addon_id};
use crate::desk::Mail;
use crate::hosts::Hosts;
use crate::restore::Known;
use crate::run::{World, serve_with};
use crate::service::Tell;
use crate::service::tokens::{NAME, Tokens};
use crate::settings::{self, CloudStorageSettings};
use crate::target::Ways;
use crate::target::addresses::Reads;
use crate::ui::{Ask, Model};
use crate::{Ended, Setup};

/// Why a helper's `expect` cannot fail in a sound test.
pub const OWN: &str = "the test's own files, pipes and names are sound";

/// Names the event a test waits for next, so a test that hangs says what never came.
pub fn waits_for(what: &str) {
    eprintln!("waits for: {what}");
}

const DAY_MS: i64 = 86_400_000;
static NEXT: AtomicU32 = AtomicU32::new(0);

pub fn in_game() -> RecorderState {
    RecorderState::Buffering { game: GameId::new("test") }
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

/// The recorder's pipe, served by the test.
pub struct FakeRecorder {
    server: IpcServer,
    state: Arc<Mutex<RecorderState>>,
    delivered: Arc<AtomicU64>,
    asked: Receiver<()>,
}

impl FakeRecorder {
    /// Starts on `pipe` and says `state`; `before` reports reached the add-on from the ones before.
    fn start(pipe: &str, state: RecorderState, before: u64) -> Self {
        let state = Arc::new(Mutex::new(state));
        let delivered = Arc::new(AtomicU64::new(before));
        let sender: Arc<OnceLock<NoticeSender>> = Arc::default();
        let (held, answers, sent) =
            (Arc::clone(&state), Arc::clone(&sender), Arc::clone(&delivered));
        let (ask, asked) = mpsc::channel();
        let server = IpcServer::start(pipe, move |client, command| {
            if matches!(command, Command::QueryStatus) {
                let _test_gone = ask.send(());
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

    fn report(&self) {
        let clients = u64::try_from(self.server.notices().clients().len()).expect(OWN);
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.server.broadcast(&status_of(&state)).expect(OWN);
        self.delivered.fetch_add(clients, Ordering::SeqCst);
    }

    fn reports(&self) -> u64 {
        self.delivered.load(Ordering::SeqCst)
    }
}

/// The preview strip every clip of these tests has.
pub const STRIP: &[u8] = b"a strip";

/// What a [`FakeWorker`] does with its next jobs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Work {
    #[default]
    Makes,
    Fails(ExportFailure),
    /// It waits until it is told to cancel.
    Waits,
}

/// The recorder's program as the maker of a link's file: it writes a clip that plays, one with
/// H.264 for a preset, or does not.
#[derive(Default)]
pub struct FakeWorker {
    pub work: Mutex<Work>,
    /// The jobs it got; the source of each was there, and the input of an overlay beside it.
    pub jobs: Mutex<Vec<ExportJob>>,
}

impl Exporter for FakeWorker {
    fn start(&self, job: &Path) -> std::io::Result<Worker> {
        let job = ExportJob::from_json(&fs::read_to_string(job)?)?;
        assert!(job.source.is_file(), "there is something to make it of");
        let has_input = input_path(&job.source).is_file();
        assert!(job.overlay.is_none() || has_input, "there is something to draw");
        let work = *self.work.lock().unwrap_or_else(PoisonError::into_inner);
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner).push(job.clone());
        let ((words, input), (output, mut notices)) = (pipe()?, pipe()?);
        let worker = std::thread::spawn(move || {
            let mut words = BufReader::new(words).lines();
            let second = TimeSpan::from_secs(1);
            let notice = match work {
                Work::Makes => {
                    if job.video == VideoAsk::Keep {
                        write_clip(&job.destination, &[AudioTrackKind::Game], None);
                    } else {
                        write_nal_clip(&job.destination, VideoCodec::H264);
                    }
                    let (duration, elapsed) = (second, second);
                    let bytes = ByteSize::from_bytes(1);
                    ExportNotice::Done { frames: 1, duration, elapsed, bytes, passes: 1 }
                }
                Work::Fails(reason) => ExportNotice::Failed { reason, detail: String::new() },
                Work::Waits => {
                    let said = words.next().expect("a word").expect(OWN);
                    assert_eq!(said, EXPORT_CANCEL);
                    let reason = ExportFailure::Cancelled;
                    ExportNotice::Failed { reason, detail: String::new() }
                }
            };
            writeln!(notices, "{}", notice.to_line().expect(OWN)).expect(OWN);
        });
        Ok(Worker {
            input: Box::new(input),
            output: Box::new(output),
            ended: Box::new(move || {
                worker.join().map_err(|_| std::io::Error::other("it panicked"))
            }),
        })
    }
}

/// A line the tests' own traffic never makes busy, tested on the interface the stand-in is reached
/// on, so no test of it is due.
fn tested() -> NetworkLimits {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let sample = LineCounters::to(loopback).sample(Timestamp::from_hns(1));
    let interface = sample.expect("Windows reads the loopback interface's counters").interface;
    let (at, upload) = (WallTime::from_unix_millis(1_794_400_000_000), Bitrate::from_mbps(100));
    NetworkLimits {
        line: Some(NetworkLimits::LINE.1),
        measured: Some(LineMeasurement { at, interface, upload, download: None }),
        ..NetworkLimits::default()
    }
}

/// The id of clip `number` in this test process: the clip's lock is named by its id and shared by
/// the whole session, so another process's clip of the same number would hold it.
pub fn clip_id(number: u128) -> ClipId {
    ClipId::from_u128(u128::from(std::process::id()) << 64 | number)
}

/// One test's folders, names, keys and service (module doc).
pub struct Rig {
    unique: String,
    dir: PathBuf,
    pub paths: AppPaths,
    clock: RefCell<Arc<Steps>>,
    /// In memory: the Credential Manager is not what these tests are about.
    keys: KeyStore,
    pub service: StandIn,
    /// Where the real service listens, for a test whose runs speak to it.
    pub real: Option<u16>,
    /// Windows calls the connection a metered one.
    pub is_metered: bool,
    /// The recorder's program, as far as a link needs it.
    pub worker: Arc<FakeWorker>,
}

impl Rig {
    /// The add-on switched on and set to upload what is older than a day, nobody signed in, and a
    /// service whose plan has `limit` bytes.
    pub fn new(limit: u64) -> Self {
        let unique = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = std::env::temp_dir().join(format!("bsp-addon-backspin-cloud-{unique}"));
        let _absent = fs::remove_dir_all(&dir);
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        for folder in [paths.config_dir(), paths.local_dir()] {
            fs::create_dir_all(folder).expect(OWN);
        }
        let mut base = Settings::default();
        base.addons.set_enabled(addon_id(), true);
        settings_file::save(&paths, &base).expect(OWN);
        let own = CloudStorageSettings {
            upload_after: UploadAge { count: 1, unit: AgeUnit::Days },
            network: tested(),
            ..CloudStorageSettings::default()
        };
        settings::save(&paths, &own).expect(OWN);
        let clock =
            Steps::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_500_000_000));
        let service = StandIn::start(limit);
        Self {
            unique,
            dir,
            paths,
            clock: RefCell::new(clock),
            keys: KeyStore::in_memory(),
            service,
            real: None,
            is_metered: false,
            worker: Arc::default(),
        }
    }

    /// The clock of the run that goes, or of the last one.
    pub fn clock(&self) -> Arc<Steps> {
        Arc::clone(&self.clock.borrow())
    }

    /// A rig whose user signed in before.
    pub fn signed_in(limit: u64) -> Self {
        let rig = Self::new(limit);
        let token = Secret::new(rig.service.refresh_token());
        rig.keys().store_secret(NAME, &token).expect(OWN);
        rig
    }

    /// Such a rig whose clips are too young to go up by themselves. A test that sends one by hand
    /// needs it: a clip that is due goes up in real time as soon as the add-on may, before the
    /// ask or after it.
    pub fn by_hand(limit: u64) -> Self {
        let rig = Self::signed_in(limit);
        let mut own = settings::load(&rig.paths).settings;
        own.upload_after = UploadAge { count: 12, unit: AgeUnit::Months };
        settings::save(&rig.paths, &own).expect(OWN);
        rig
    }

    /// Changes the network limits in the settings of the next run.
    pub fn limits(&self, change: impl FnOnce(&mut NetworkLimits)) {
        let mut own = settings::load(&self.paths).settings;
        change(&mut own.network);
        settings::save(&self.paths, &own).expect(OWN);
    }

    pub fn keys(&self) -> KeyStore {
        self.keys.clone()
    }

    /// What a target of its own works with, for a test without the add-on's program.
    pub fn ways(&self) -> Ways {
        let clock = self.clock() as Arc<dyn Clock>;
        let tell: Tell = Arc::new(|_news| ());
        let hosts = Hosts::loopback(self.service.port());
        let tokens = Tokens::new(hosts, self.keys(), Arc::clone(&clock), Arc::clone(&tell));
        Ways {
            tokens: Arc::new(tokens),
            reads: Arc::new(Reads::new(Arc::clone(&clock))),
            clock,
            timing: Pacing::Stepped(self.clock()).timing(),
            journals: self.paths.local_dir().to_path_buf(),
            speed_test: self.paths.local_dir().join("speed-test.json"),
            clearing: Arc::default(),
            known: Arc::new(Known::load(&self.paths)),
            tell,
        }
    }

    /// The refresh token the key store holds.
    pub fn stored_token(&self) -> Option<String> {
        self.keys().load_secret(NAME).expect(OWN).map(|token| token.expose().to_owned())
    }

    /// A clip of `len` bytes, a week old by its sidecar and by its file.
    pub fn clip(&self, id: u128, len: usize) -> PathBuf {
        let bytes: Vec<u8> = (0..len as u64)
            .map(|at| (at.wrapping_mul(2_654_435_761) >> 13).to_le_bytes()[0])
            .collect();
        self.clip_of(id, |video| fs::write(video, bytes).expect(OWN))
    }

    /// Such a clip that plays: a picture of 320x180 with `sounds` sound tracks.
    pub fn mp4(&self, id: u128, sounds: usize) -> PathBuf {
        let kinds = vec![AudioTrackKind::Game; sounds];
        self.clip_of(id, |video| {
            write_clip(video, &kinds, None);
        })
    }

    /// A clip in 4:4:4.
    pub fn full_chroma(&self, id: u128) -> PathBuf {
        self.clip_of(id, |video| {
            write_full_chroma_clip(video);
        })
    }

    /// The clip whose file `write` makes.
    fn clip_of(&self, id: u128, write: impl FnOnce(&Path)) -> PathBuf {
        let folder = self.paths.clips_dir().join("Test Game");
        fs::create_dir_all(&folder).expect(OWN);
        let video = folder.join(format!("clip {id}.mp4"));
        write(&video);
        fs::write(video.with_extension("jpg"), b"a picture").expect(OWN);
        let created = self.clock().wall_now().as_unix_millis() - 7 * DAY_MS;
        let file = fs::File::options().write(true).open(&video).expect(OWN);
        let age = Duration::from_millis(u64::try_from(created).expect(OWN));
        file.set_modified(UNIX_EPOCH + age).expect(OWN);
        let mut sidecar: Sidecar = serde_json::from_str(
            r#"{"version":5,"id":"1","game":"test","game_name":"Test Game","kind":"auto",
            "created":1,"duration":10,"video":{"codec":"av1","width":1,"height":1,
            "frame_rate":{"num":60,"den":1},"bitrate":1}}"#,
        )
        .expect(OWN);
        sidecar.id = clip_id(id);
        sidecar.created = WallTime::from_unix_millis(created);
        library::write_new(&sidecar, &video).expect(OWN);
        video
    }

    /// The copy the sidecar of `video` names, read from the file itself: the video may be gone.
    pub fn copy(video: &Path) -> Option<CloudCopy> {
        let json = fs::read(video.with_extension("json")).expect(OWN);
        let sidecar: Sidecar = serde_json::from_slice(&json).expect(OWN);
        CloudCopy::all_of(&sidecar, BACKSPIN_CLOUD).next()
    }

    /// Runs the add-on while the recorder says `state`, or says nothing at all.
    pub fn run(&self, state: Option<RecorderState>) -> Running<'_> {
        // The rests of a run are counted from its start, so each gets a clock of its own, which
        // goes on where the last one stood.
        let last = self.clock();
        let clock = Steps::new(last.now(), last.wall_now());
        self.clock.replace(Arc::clone(&clock));
        let run = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!(r"\\.\pipe\Backspin.test.backspin-cloud.{}.{run}", self.unique);
        let recorder_pipe = format!("{name}.recorder");
        let recorder = state.map(|state| FakeRecorder::start(&recorder_pipe, state, 0));
        let (held, let_go) = mpsc::channel();
        let setup = Setup {
            paths: self.paths.clone(),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            recorder_pipe: recorder_pipe.clone(),
            addon_pipe: name.clone(),
            data_pipes: format!("cloud-test-{}-{run}", self.unique),
            instance: format!("test.backspin-cloud.{}", self.unique),
            keys: self.keys(),
            pacing: Pacing::Stepped(Arc::clone(&clock)),
            // No window of this PC is a game's.
            in_front: Arc::new(InFront::new(Arc::new(|| None))),
            own_process: false,
            has_switch: true,
            system_language: Language::of_tag("en").expect("the app speaks English"),
        };
        let (opened, browser) = mpsc::channel();
        let world = World {
            hosts: Hosts::loopback(self.real.unwrap_or_else(|| self.service.next_door())),
            browser: Arc::new(move |address| {
                opened.send(address.to_owned()).map_err(std::io::Error::other)
            }),
            connection: if self.is_metered {
                || Ok(Connection { internet: true, metered: true })
            } else {
                || Ok(Connection { internet: true, metered: false })
            },
            exporter: Arc::clone(&self.worker) as Arc<dyn Exporter>,
            film_strip: |_file, _size| Some(STRIP.to_vec()),
            held,
        };
        let ((end, ended), (give, ends)) = (mpsc::channel(), mpsc::channel());
        std::thread::spawn(move || {
            let served = serve_with(setup, world, |post, model| {
                let _test_gone = give.send((post.clone(), Arc::clone(model)));
            });
            let _test_gone = end.send(served);
        });
        let (post, model) = ends.recv().expect("the add-on is built");
        // Its pipe stands before its control thread first rests.
        clock.wait_rest(0);
        let (sender, events) = mpsc::channel();
        let app = AddonClient::connect(&name, move |event| {
            let _test_gone = sender.send(event);
        })
        .expect("the add-on serves its pipe");
        let jobs = AtomicU64::new(1);
        Running {
            rig: PhantomData,
            clock,
            recorder_pipe,
            recorder,
            ended_reports: 0,
            post,
            model,
            browser,
            app,
            events,
            ended,
            let_go,
            jobs,
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _in_use = fs::remove_dir_all(&self.dir);
    }
}

/// The add-on as it runs, and what a test reaches it by.
pub struct Running<'a> {
    rig: PhantomData<&'a Rig>,
    clock: Arc<Steps>,
    recorder_pipe: String,
    recorder: Option<FakeRecorder>,
    /// The reports of the recorder that ended.
    ended_reports: u64,
    post: Post<Mail>,
    model: Arc<Mutex<Model>>,
    /// The addresses it opened in the browser.
    pub browser: Receiver<String>,
    app: AddonClient,
    events: Receiver<AddonEvent>,
    ended: Receiver<std::io::Result<Ended>>,
    /// Closes with the last thread that can use the sign-in ([`World::held`]).
    let_go: Receiver<()>,
    jobs: AtomicU64,
}

impl Running<'_> {
    pub fn page(&self) -> Model {
        self.model.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// What the user does on the page.
    pub fn ask(&self, ask: Ask) {
        self.post.own(Mail::View(ask));
    }

    /// Blocks until the page shows what `wanted` holds for, looking each time the add-on rests
    /// after an answer of one of its threads. The clock stands still.
    pub fn until(&self, wanted: impl Fn(&Model) -> bool) -> Model {
        waits_for("the page");
        for answers in 0.. {
            self.clock.wait_answers(answers);
            let page = self.page();
            if wanted(&page) {
                return page;
            }
        }
        unreachable!("every answer was counted")
    }

    /// Lets `seconds` of the clock pass, the recorder reporting each.
    pub fn pass(&self, seconds: u32) {
        for _ in 0..seconds {
            self.clock.advance(TimeSpan::from_secs(1));
            if let Some(recorder) = &self.recorder {
                recorder.report();
            }
            self.clock.wait_rest(self.reports());
        }
    }

    fn reports(&self) -> u64 {
        self.recorder.as_ref().map_or(self.ended_reports, FakeRecorder::reports)
    }

    /// The recorder says `state` from now on, and the add-on has heard it.
    pub fn recorder_says(&self, state: RecorderState) {
        let recorder = self.recorder.as_ref().expect(OWN);
        *recorder.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
        recorder.report();
        self.clock.wait_rest(recorder.reports());
    }

    /// Lets the add-on hear that no game runs, for longer than the gate asks.
    pub fn open_the_gate(&self) {
        waits_for("the recorder is asked");
        let recorder = self.recorder.as_ref().expect(OWN);
        recorder.asked.recv().expect("the add-on asks the recorder");
        self.recorder_says(RecorderState::WaitingForGame);
        self.pass(62);
    }

    /// Lets the add-on, which has something to send, see its line quiet for longer than that gate
    /// asks.
    pub fn quiet_the_line(&self) {
        self.pass(32);
    }

    /// Runs the add-on's action `action` on `clip`; its job's number.
    pub fn invoke(&self, action: &str, clip: u128) -> u64 {
        self.pick((action, None), clip)
    }

    /// Runs `action` with the answer `choice` to its question; its job's number.
    pub fn pick(&self, (action, choice): (&str, Option<&str>), clip: u128) -> u64 {
        let job = self.jobs.fetch_add(1, Ordering::Relaxed);
        let clip = Some(clip_id(clip).to_string());
        let (action, choice) = (action.to_owned(), choice.map(str::to_owned));
        self.send(&ToAddon::Invoke { job, action, clip, choice });
        job
    }

    /// The entries of the menu of `clip` in an app that copies a job's text, or in an older one.
    pub fn menu(&self, clip: u128, copies_text: bool) -> Vec<Action> {
        let ask = self.jobs.fetch_add(1, Ordering::Relaxed);
        let clips = vec![clip_id(clip).to_string()];
        self.send(&ToAddon::ClipActions { ask, clips, copies_text, video: None });
        self.message("the menu", |message| match message {
            FromAddon::Actions { ask: asked, offers } if *asked == ask => {
                Some(offers.iter().flat_map(|offer| offer.actions.clone()).collect())
            }
            _ => None,
        })
    }

    /// The sentence and the text for the clipboard `job` ended with; `Err` when it failed.
    pub fn copied(&self, job: u64) -> Result<(Option<String>, Option<String>), String> {
        self.message("the job ends", |message| match message {
            FromAddon::Done { job: done, sentence, copies, .. } if *done == job => {
                Some(Ok((sentence.clone(), copies.clone())))
            }
            FromAddon::Failed { job: done, sentence } if *done == job => {
                Some(Err(sentence.clone()))
            }
            _ => None,
        })
    }

    pub fn send(&self, command: &ToAddon) {
        self.app.send(command).expect(OWN);
    }

    /// The first message `pick` takes, past every other.
    pub fn message<T>(&self, what: &str, pick: impl Fn(&FromAddon) -> Option<T>) -> T {
        waits_for(what);
        let mut last = None;
        loop {
            match self.events.recv() {
                Ok(AddonEvent::Notice(message)) => {
                    if let Some(picked) = pick(&message) {
                        return picked;
                    }
                    last = Some(message);
                }
                other => panic!("{what}: {other:?} after {last:?}; the page: {:?}", self.page()),
            }
        }
    }

    /// Blocks until the add-on said that the sidecar of `clip` changed.
    pub fn changed(&self, clip: u128) {
        self.all_changed([clip]);
    }

    /// Blocks until the add-on said so of every one of `clips`, in any order: they go up side by
    /// side.
    pub fn all_changed(&self, clips: impl IntoIterator<Item = u128>) {
        let mut left: Vec<String> =
            clips.into_iter().map(|clip| clip_id(clip).to_string()).collect();
        while !left.is_empty() {
            let changed = self.message("the clip changes", |message| match message {
                FromAddon::ClipChanged { clip } => Some(clip.clone()),
                _ => None,
            });
            left.retain(|clip| *clip != changed);
        }
    }

    /// The sentence `job` ended with; `Err` when it failed.
    pub fn done(&self, job: u64) -> Result<Option<String>, String> {
        self.message("the job ends", |message| match message {
            FromAddon::Done { job: done, sentence, .. } if *done == job => {
                Some(Ok(sentence.clone()))
            }
            FromAddon::Failed { job: done, sentence } if *done == job => {
                Some(Err(sentence.clone()))
            }
            _ => None,
        })
    }

    /// What `job` did to the clip; `Err` when it failed.
    pub fn outcome(&self, job: u64) -> Result<Outcome, String> {
        self.message("the job ends", |message| match message {
            FromAddon::Done { job: done, outcome, .. } if *done == job => Some(Ok(*outcome)),
            FromAddon::Failed { job: done, sentence } if *done == job => {
                Some(Err(sentence.clone()))
            }
            _ => None,
        })
    }

    /// How long the add-on at rest would sleep in the product.
    pub fn sleeps(&self) -> Option<TimeSpan> {
        self.clock.wait_rest(self.reports());
        self.clock.sleeps()
    }

    /// The recorder ends.
    pub fn end_recorder(&mut self) {
        self.ended_reports = self.reports();
        drop(self.recorder.take());
    }

    /// Another recorder starts on the pipe of the one that ended, and the add-on finds it in the
    /// `seconds` that pass and hears that no game runs.
    pub fn start_recorder(&mut self, seconds: u32) {
        let state = RecorderState::WaitingForGame;
        self.recorder =
            Some(FakeRecorder::start(&self.recorder_pipe, state.clone(), self.ended_reports));
        self.pass(seconds);
        let asked = self.recorder.as_ref().map(|recorder| recorder.asked.recv());
        assert_eq!(asked, Some(Ok(())), "the add-on finds the recorder");
        self.recorder_says(state);
    }

    /// Ends the program and waits for its end, and for its threads that can use the sign-in, which
    /// the end of its process rules out for the real one: a late one wrote down the clips it knew
    /// after the test had set the PC up again, or spent the refresh token of what came next.
    pub fn stop(self) {
        self.send(&ToAddon::Shutdown);
        let ended = self.ended.recv().expect("the program ends");
        assert_eq!(ended.expect(OWN), Ended::Stopped);
        waits_for("the run's last thread");
        assert!(self.let_go.recv().is_err(), "nobody sends on it");
    }
}
