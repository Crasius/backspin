//! What the process tests share: the test's own folders, pipes and keys, a recorder the test speaks
//! for, the host with the add-on in it, the app's two pipes and the browser.
//!
//! No helper waits a time. The clock is the test's (`bsp_storage::pacing`); what a thread answers in
//! real time is waited for as the answer it is ([`Running::until`]). No wait has a bound.

use std::cell::RefCell;
use std::fs;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use backspin::test::Bare;
use backspin_cloud::Cloud;
use backspin_contract::link::{About, Cause, Condition, FromHost, ToHost, Who};
use backspin_contract::message::{Changed, FromAddon, ToAddon, ViewId};
use backspin_contract::op::{Answer, Op, Question, Target};
use backspin_contract::package::{Permission, Wish};
use backspin_contract::place::{Content, Place};
use backspin_contract::view::{MenuEntry, Value};
use backspin_contract::{Blob, CONTRACT, decode, encode};
use bsp_addon_stage::package_of;
use bsp_cloud::gate::Connection;
use bsp_cloud::secret::Secret;
use bsp_cloud::settings::{LineMeasurement, NetworkLimits, TargetId};
use bsp_cloud::{CloudCopy, KeyStore, LineCounters};
use bsp_host::testing::{Doors, InTest, Natives};
use bsp_host::{Compile, Host, Launch, Seams, Storages};
use bsp_ipc::storage::message::{FromStorage, Outcome, ToStorage};
use bsp_ipc::{HostClient, PipeEvent, StorageClient, StorageEvent, storage_pipe_name};
use bsp_media::test_support::{write_clip, write_full_chroma_clip};
use bsp_model::addon::AddonId;
use bsp_model::clip::{AudioTrackKind, Sidecar};
use bsp_model::ids::ClipId;
use bsp_model::scratch::Folder;
use bsp_model::settings::Settings;
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};
use bsp_model::units::Bitrate;
use bsp_storage::pacing::{Pacing, Steps};
pub(crate) use bsp_storage::testing::in_game;
use bsp_storage::testing::{FakeWorker, Recorder, STRIP};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::input::input_path;
use bsp_store::packages::{PACKAGE_FILE, SHIPPED_FOLDER, file_name};
use bsp_store::{AppPaths, library, settings_file};
use bsp_wasm::Limits;
use serde_json::{Value as Json, json};

use super::page::{Board, Model, Now};
use super::service::StandIn;

/// Why a helper's `expect` cannot fail in a sound test.
pub const OWN: &str = "the test's own files, pipes and names are sound";
/// The add-on, as its package and as the clips call it.
pub const CLOUD: &str = "backspin-cloud";
/// What main kept the sign-in as.
const SESSION: &str = "backspin-cloud.sign-in";
const HOST: &str = "cloud.backspin-clips.com";

/// Names the event a test waits for next, so a test that hangs says what never came.
#[expect(clippy::print_stderr, reason = "a test that hangs says what never came")]
pub fn waits_for(what: &str) {
    eprintln!("waits for: {what}");
}

const DAY_MS: i64 = 86_400_000;
static NEXT: AtomicU32 = AtomicU32::new(0);

pub fn addon_id() -> AddonId {
    AddonId::new(CLOUD).expect(OWN)
}

/// The name the copies of the account `email` are known by.
pub fn account_id(email: &str) -> TargetId {
    use sha2::{Digest as _, Sha256};
    let digest = Sha256::digest(email.trim().to_lowercase().as_bytes());
    let hex = digest.iter().take(16).fold(String::new(), |hex, byte| hex + &format!("{byte:02x}"));
    TargetId::new(&format!("account-{hex}")).expect(OWN)
}

/// A line the tests' own traffic never makes busy, tested on the interface the stand-in is reached
/// on, so no test of it is due.
fn tested() -> NetworkLimits {
    let loopback = std::net::Ipv4Addr::LOCALHOST.into();
    let sample = LineCounters::to(loopback).sample(Timestamp::from_hns(1));
    let interface = sample.expect("Windows reads the loopback interface's counters").interface;
    let (at, upload) = (WallTime::from_unix_millis(1_794_400_000_000), Bitrate::from_mbps(100));
    NetworkLimits {
        line: Some(NetworkLimits::LINE.1),
        measured: Some(LineMeasurement { at, interface, upload }),
        ..NetworkLimits::default()
    }
}

/// The id of clip `number` in this test process: the clip's lock is named by its id and shared by
/// the whole session, so another process's clip of the same number would hold it.
pub fn clip_id(number: u128) -> ClipId {
    ClipId::from_u128(u128::from(std::process::id()) << 64 | number)
}

/// Nothing is compiled: the add-on runs in this process.
struct NoCompiler;

impl Compile for NoCompiler {
    fn compile(&self, _: &[u8], _: &Path) -> Result<(), String> {
        Err("the add-on runs in the test".to_owned())
    }
}

/// What the user set up in the add-on of main, which the add-on takes over at its first start.
#[derive(Clone)]
pub struct Rules {
    /// Clips go once they are so old, in days.
    pub after_days: u32,
    pub frees_space: bool,
    pub network: NetworkLimits,
}

/// One test's folders, names, keys and service (module doc).
pub struct Rig {
    unique: String,
    dir: Folder,
    pub paths: AppPaths,
    clock: RefCell<Arc<Steps>>,
    /// In memory: the Credential Manager is not what these tests are about.
    keys: KeyStore,
    pub service: StandIn,
    /// Windows calls the connection a metered one.
    pub is_metered: bool,
    /// The recorder's program, as far as a link needs it.
    pub worker: Arc<FakeWorker>,
    rules: RefCell<Rules>,
    has_account: bool,
}

impl Rig {
    /// The add-on switched on and set to upload what is older than a day, nobody signed in, and a
    /// service whose plan has `limit` bytes.
    pub fn new(limit: u64) -> Self {
        // What the host and the storage log is the first thing a test that hangs or fails is read by.
        let logs = tracing_subscriber::fmt().with_ansi(false).with_writer(std::io::stderr);
        let _is_there = logs.try_init();
        let unique = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = Folder::new("bsp-addon-stage-cloud");
        let paths = AppPaths::new(dir.join("config"), dir.join("local"), dir.join("clips"));
        for folder in [paths.config_dir(), paths.local_dir(), paths.clips_dir()] {
            fs::create_dir_all(folder).expect(OWN);
        }
        let mut base = Settings::default();
        base.addons.set_enabled(addon_id(), true);
        settings_file::save(&paths, &base).expect(OWN);
        let mut package = package_of::<Cloud>(CLOUD, "Backspin Cloud", "cloud");
        // The stand-in lies on this PC, and so does the line that is watched: it leads to the first.
        let permission = Permission::Internet("127.0.0.1".to_owned());
        let reason = "to keep your clips".to_owned();
        package.setup.permissions.insert(0, Wish { permission, reason });
        let folder = dir.join("programs").join(SHIPPED_FOLDER).join(CLOUD);
        fs::create_dir_all(folder.join("locales")).expect(OWN);
        fs::write(folder.join(PACKAGE_FILE), serde_json::to_vec(&package).expect(OWN)).expect(OWN);
        for language in ["de", "es"] {
            let own = format!("../../addons/backspin-cloud/locales/{language}.json");
            let words = Path::new(env!("CARGO_MANIFEST_DIR")).join(own);
            fs::copy(words, folder.join("locales").join(format!("{language}.json"))).expect(OWN);
        }
        let clock =
            Steps::new(Timestamp::from_hns(1), WallTime::from_unix_millis(1_794_500_000_000));
        let rules = Rules { after_days: 1, frees_space: false, network: tested() };
        let rig = Self {
            unique,
            dir,
            paths,
            clock: RefCell::new(clock),
            keys: KeyStore::in_memory(),
            service: StandIn::start(limit),
            is_metered: false,
            worker: Arc::default(),
            rules: RefCell::new(rules),
            has_account: false,
        };
        rig.keep_rules();
        rig
    }

    /// The clock of the run that goes, or of the last one.
    pub fn clock(&self) -> Arc<Steps> {
        Arc::clone(&self.clock.borrow())
    }

    /// A rig whose user signed in before, in the add-on of main.
    pub fn signed_in(limit: u64) -> Self {
        let mut rig = Self::new(limit);
        rig.has_account = true;
        rig.keep_rules();
        let token = Secret::new(rig.service.refresh_token());
        rig.keys.before().store_secret(SESSION, &token).expect(OWN);
        rig
    }

    /// Such a rig whose clips are too young to go up by themselves. A test that sends one by hand
    /// needs it: a clip that is due goes up in real time as soon as the add-on may, before the
    /// ask or after it.
    pub fn by_hand(limit: u64) -> Self {
        let rig = Self::signed_in(limit);
        rig.rules(|rules| rules.after_days = 365);
        rig
    }

    /// Changes what the user had set up before the first run.
    pub fn rules(&self, change: impl FnOnce(&mut Rules)) {
        change(&mut self.rules.borrow_mut());
        self.keep_rules();
    }

    /// Writes main's settings of the add-on.
    fn keep_rules(&self) {
        let own = self.rules.borrow();
        let account = self.has_account.then(|| account_id("ada@example.com"));
        let settings = json!({
            "upload_after": { "count": own.after_days, "unit": "days" },
            "after_upload": if own.frees_space { "remove" } else { "keep" },
            "network": own.network,
            "account": account,
        });
        let folder = self.paths.addon_dir(&addon_id());
        fs::create_dir_all(&folder).expect(OWN);
        fs::write(folder.join("settings.json"), settings.to_string()).expect(OWN);
    }

    /// The refresh token the key store holds.
    pub fn stored_token(&self) -> Option<String> {
        let taken_over = self.keys.before().load_secret(SESSION).expect(OWN);
        let held =
            taken_over.or_else(|| self.keys.load_secret(&file_name("account")).expect(OWN))?;
        // One that was renewed is kept with its access.
        let text = held.expose().to_owned();
        let token = |kept: Json| Some(kept.get("refresh_token")?.as_str()?.to_owned());
        serde_json::from_str(&text).ok().and_then(token).or(Some(text))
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
        library::write_new(&Catalogue::of(&self.paths), &sidecar, &video).expect(OWN);
        video
    }

    /// The copy the sidecar of `video` names, read from the file itself: the video may be gone.
    pub fn copy(video: &Path) -> Option<CloudCopy> {
        let json = fs::read(video.with_extension("json")).expect(OWN);
        let sidecar: Sidecar = serde_json::from_slice(&json).expect(OWN);
        CloudCopy::all_of(&sidecar, CLOUD).next()
    }

    fn storages(&self, clock: &Arc<Steps>, (named, recorder): (&str, &str)) -> Storages {
        Storages {
            clock: Arc::clone(clock) as Arc<dyn Clock>,
            pacing: Pacing::Stepped(Arc::clone(clock)),
            recorder_pipe: recorder.to_owned(),
            named: named.to_owned(),
            exporter: Arc::clone(&self.worker) as _,
            film_strip: |_file, _size| Some(STRIP.to_vec()),
            connection: if self.is_metered {
                || Ok(Connection { internet: true, metered: true })
            } else {
                || Ok(Connection { internet: true, metered: false })
            },
        }
    }

    /// Runs the add-on while the recorder says `state`, or says nothing at all.
    pub fn run(&self, state: Option<RecorderState>) -> Running<'_> {
        // The rests of a run are counted from its start, so each gets a clock of its own, which
        // goes on where the last one stood.
        let last = self.clock();
        let clock = Steps::new(last.now(), last.wall_now());
        self.clock.replace(Arc::clone(&clock));
        let run = NEXT.fetch_add(1, Ordering::Relaxed);
        let named = format!("-cloud-{}-{run}", self.unique);
        let recorder_pipe = format!(r"\\.\pipe\Backspin.test.cloud.recorder{named}");
        let recorder = state.map(|state| Recorder::start(&recorder_pipe, state, 0));
        let board = Board::default();
        let door = format!("http://127.0.0.1:{}", self.service.next_door());
        let in_test = InTest {
            native: Some(watched(board.clone())),
            doors: Doors(Arc::new(vec![(HOST, door)])),
        };
        let storages = Some(self.storages(&clock, (&named, &recorder_pipe)));
        let (keys, pipe) =
            (self.keys.clone(), format!(r"\\.\pipe\Backspin.test.cloud.host{named}"));
        self.service.set(|state| state.is_early = true);
        let host = Host::start(Launch {
            paths: self.paths.clone(),
            programs: self.dir.join("programs"),
            pipe: pipe.clone(),
            compiler: Box::new(NoCompiler),
            secrets: Box::new(move |_| keys.clone()),
            limits: Limits::default(),
            seams: Seams { storages, in_test, ..Seams::default() },
            language: &bsp_i18n::LANGUAGES[0],
            stays: true,
        })
        .expect("the host starts");
        let app = App::connect(&pipe, &format!("{CLOUD}{named}"), &board, self.paths.clone());
        let running = Running {
            rig: PhantomData,
            clock,
            recorder_pipe,
            recorder,
            ended_reports: 0,
            board,
            host: Some(host),
            app,
            views: AtomicU64::new(PAGE + 1),
            open_menu: AtomicU64::new(0),
            jobs: AtomicU64::new(1),
        };
        running.app.shows(PAGE, &running.page_of(&Place::Settings), About::None);
        running.board.until("the page", |now| now.page.is_some().then_some(()));
        running.has_storage();
        self.service.set(|state| state.is_early = false);
        running
    }
}

/// Runs the add-on in the host's own thread and tells `board` after each message how things stand.
fn watched(board: Board) -> Natives {
    Arc::new(move |id, answers| {
        assert_eq!(id, CLOUD);
        let answers: Rc<dyn Fn(Question) -> Answer> = Rc::from(answers);
        let own = Rc::clone(&answers);
        let bare = Bare::start::<Cloud>(id, move |question| own(question));
        let board = board.clone();
        Box::new(move |message| {
            let changed = match &message {
                ToAddon::Changed(Changed::Clips(clips)) => clips.clone(),
                _ => Vec::new(),
            };
            let said = bare.handle(message);
            look(&board, &said, &*answers);
            if !changed.is_empty() {
                board.set(|now| now.changed_clips.extend(changed));
            }
            said
        })
    })
}

fn look(board: &Board, said: &[FromAddon], answers: &dyn Fn(Question) -> Answer) {
    let saved = |name: &str| {
        let kept = said.iter().rev().find_map(|said| match said {
            FromAddon::Do { op: Op::Save { name: own, value }, .. } if own == name => {
                Some(value.clone())
            }
            _ => None,
        });
        kept.or_else(|| match answers(Question::Saved(name.to_owned())) {
            Answer::Saved(value) => value,
            _ => None,
        })
    };
    let known = saved("Known");
    let Answer::Storage(storage) = answers(Question::Storage) else { return };
    let placed = said.iter().rev().find_map(|said| match said {
        FromAddon::Shown { view: ViewId(0), content, .. } if !content.0.is_empty() => {
            Some(matches!(decode(&content.0), Ok(Content::Storage(_))))
        }
        _ => None,
    });
    board.set(|now| {
        now.known = known;
        now.storage = storage.map(|own| *own).unwrap_or_default();
        now.is_placed = placed.unwrap_or(now.is_placed);
    });
}

/// The view of the page; those after it are menus and questions.
const PAGE: u64 = 1;

/// The app at its two pipes.
struct App {
    /// What hears the host answers it too, so both hold the client, and the app's end takes it.
    host: Arc<Mutex<Option<HostClient>>>,
    storage: Mutex<Option<StorageClient>>,
    storage_pipe: String,
    board: Board,
    /// The addresses it opened in the browser.
    browser: Receiver<String>,
}

impl App {
    fn connect(pipe: &str, storage: &str, board: &Board, paths: AppPaths) -> Self {
        let (opened, browser) = mpsc::channel();
        let host = Arc::<Mutex<Option<HostClient>>>::default();
        let (answers, own) = (Arc::clone(&host), board.clone());
        let client = HostClient::connect(pipe, move |event| {
            if let PipeEvent::Notice(notice) = event {
                heard(notice, (&own, &opened), &paths, |message| {
                    let line = answers.lock().unwrap_or_else(PoisonError::into_inner);
                    // The host may just end, and the app too.
                    let _over = line.as_ref().map(|line| line.send(&message));
                });
            }
        });
        let client = client.expect("the host serves its pipe");
        *host.lock().expect(OWN) = Some(client);
        let app = Self {
            host,
            storage: Mutex::default(),
            storage_pipe: storage_pipe_name(storage).expect(OWN),
            board: board.clone(),
            browser,
        };
        // Whatever the host says follows this.
        app.sends(&ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: 0 });
        board.until("the add-on", |now| {
            let condition = &now.addon.condition;
            assert!(!matches!(condition, Condition::Cannot(_)), "{condition:?}");
            (!now.addon.package.id.is_empty()).then_some(())
        });
        app
    }

    fn sends(&self, message: &ToHost) {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner);
        host.as_ref().expect(OWN).send(message).expect("the host is there");
    }

    fn shows(&self, view: u64, contribution: &str, about: About) {
        let (addon, contribution) = (CLOUD.to_owned(), contribution.to_owned());
        self.sends(&ToHost::Show { view: ViewId(view), addon, contribution, about });
    }

    fn is_connected(&self) -> bool {
        let storage = self.storage.lock().unwrap_or_else(PoisonError::into_inner);
        storage.is_some() && !self.board.now().is_gone
    }

    /// Sends to the storage, once its engine is up.
    fn asks(&self, message: &ToStorage) {
        self.reaches();
        let storage = self.storage.lock().unwrap_or_else(PoisonError::into_inner);
        storage.as_ref().expect(OWN).send(message).expect("the storage is there");
    }

    /// Connects to the storage once its engine is up, as the app does with the first list that
    /// names it: what it says from then on is heard. One that ended is reached again.
    fn reaches(&self) {
        let mut storage = self.storage.lock().unwrap_or_else(PoisonError::into_inner);
        if self.board.now().is_gone {
            storage.take();
        }
        while storage.is_none() {
            self.board.until("the storage", |now| now.addon.storage.is_some().then_some(()));
            self.board.set(|now| now.is_gone = false);
            let board = self.board.clone();
            let client = StorageClient::connect(&self.storage_pipe, move |event| match event {
                StorageEvent::Notice(said) => board.set(|now| now.said.push_back(said)),
                StorageEvent::Disconnected(_) => board.set(|now| {
                    (now.is_gone, now.addon.storage) = (true, None);
                }),
            });
            match client {
                Ok(client) => *storage = Some(client),
                // The list is older than its end; another one follows.
                Err(_ended) => self.board.set(|now| now.addon.storage = None),
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let host = self.host.lock().unwrap_or_else(PoisonError::into_inner).take();
        // Waits for what hears the host, which may read the clips.
        drop(host);
    }
}

/// What the host says to the app, and what the app does about it.
fn heard(
    notice: FromHost,
    (board, opened): (&Board, &Sender<String>),
    paths: &AppPaths,
    says: impl Fn(ToHost),
) {
    match notice {
        FromHost::Welcome { addons, .. } | FromHost::Addons(addons) => board.set(|now| {
            let own = addons.into_iter().find(|own| own.package.id == CLOUD);
            now.addon = own.expect("it is installed");
        }),
        FromHost::Shown { view: ViewId(view), revision, content } => board.set(|now| {
            now.answered = now.answered.max(view);
            let content = (!content.0.is_empty()).then(|| decode(&content.0).expect(OWN));
            match content {
                Some(Content::View(page)) if view == PAGE => now.page = Some(page),
                Some(Content::Menu(entries)) => {
                    now.menus.retain(|(own, ..)| *own != view);
                    now.menus.push((view, revision, entries));
                }
                Some(Content::Cards(cards)) => {
                    let badge = cards.into_iter().flat_map(|card| card.badges).next();
                    now.badges.push_back(badge.map(|own| own.hint));
                }
                None => {
                    let menus = now.menus.iter_mut().filter(|(own, ..)| *own == view);
                    menus.for_each(|(_, at, _)| *at = revision);
                }
                Some(_) => {}
            }
            if view == PAGE {
                now.revision = revision;
            }
        }),
        FromHost::Ask { ask, op, .. } => {
            match op {
                Op::Open(Target::Url(address)) => _ = opened.send(address),
                Op::Copy(text) => board.set(|now| now.copied.push_back(text)),
                Op::Tell { text, .. } => board.set(|now| now.told.push_back(text)),
                _ => {}
            }
            says(ToHost::Answer { ask, result: Ok(Blob(encode(&()))) });
        }
        FromHost::Draw { ask, clip, file } => {
            // The input overlay, which is what there is to draw: over a clip with recorded input.
            let found = library::scan(&Catalogue::of(paths));
            let mut all = found.entries.iter().chain(&found.remote_only);
            let entry = all.find(|entry| entry.id.as_u128() == clip.0).expect("the clip");
            let is_drawn = input_path(&entry.video_path).is_file();
            if is_drawn {
                fs::write(file, b"layers").expect(OWN);
            }
            says(ToHost::Answer { ask, result: Ok(Blob(encode(&is_drawn))) });
        }
        FromHost::Failed { text, .. } => board.set(|now| now.told.push_back(text)),
        _ => {}
    }
}

/// `clip` as an add-on knows it.
fn its_id(clip: u128) -> backspin_contract::clip::ClipId {
    backspin_contract::clip::ClipId(clip_id(clip).as_u128())
}

/// What the user does on the page.
#[derive(Clone, Debug)]
pub enum Ask {
    Start,
    OpenAgain,
    AccountPage,
    /// The pointer comes back to the page.
    Back,
    /// The page opens.
    Opened,
    SignOut,
    AddClips,
    Pause(bool),
    TryAgain,
    Measure,
    /// A switch or a button of the rules and the network, by its name.
    Sets(&'static str, bool),
    Presses(&'static str),
}

/// The add-on as it runs, and what a test reaches it by.
pub struct Running<'a> {
    rig: PhantomData<&'a Rig>,
    clock: Arc<Steps>,
    recorder_pipe: String,
    recorder: Option<Recorder>,
    /// The reports of the recorder that ended.
    ended_reports: u64,
    pub board: Board,
    host: Option<Host>,
    app: App,
    views: AtomicU64,
    /// The view of the menu that is open.
    open_menu: AtomicU64,
    jobs: AtomicU64,
}

impl Running<'_> {
    /// The contribution at `place`.
    fn page_of(&self, place: &Place) -> String {
        let now = self.board.now();
        let mut all = now.addon.package.setup.contributions.iter();
        all.find(|own| own.place == *place).expect("the add-on has one").id.clone()
    }

    pub fn page(&self) -> Model {
        self.settle();
        self.board.now().model().expect("the page is drawn")
    }

    /// The next address opened in the browser.
    pub fn browses(&self) -> String {
        waits_for("the browser opens");
        self.app.browser.recv().expect("the app is there")
    }

    /// What the user does on the page.
    pub fn ask(&self, ask: &Ask) {
        let label = match ask {
            Ask::Start => "Get started",
            Ask::OpenAgain => "Open again",
            Ask::AccountPage => "Open account page",
            Ask::SignOut => "Sign out",
            Ask::AddClips => "Add to library",
            Ask::Pause(_) => "Upload clips",
            Ask::TryAgain => "Try the clips again",
            Ask::Measure => "Test speed",
            Ask::Sets(label, _) | Ask::Presses(label) => label,
            Ask::Back | Ask::Opened => "",
        };
        let value = match ask {
            Ask::Pause(is_paused) => Value::Bool(!is_paused),
            Ask::Opened | Ask::Sets(_, true) => Value::Bool(true),
            Ask::Back | Ask::Sets(_, false) => Value::Bool(false),
            _ => Value::None,
        };
        self.settle();
        let (revision, action) = self.board.until("the button", |now| {
            let action = if label.is_empty() { now.arrival() } else { now.action(label) };
            Some((now.revision, action?))
        });
        let view = ViewId(PAGE);
        self.app.sends(&ToHost::Act { view, revision, action, value, cause: Cause::User });
        self.arrives();
    }

    /// Blocks until the page shows what `wanted` holds for, looking after everything that comes.
    /// The clock stands still.
    pub fn until(&self, wanted: impl Fn(&Model) -> bool) -> Model {
        self.board.until("the page", |now| now.model().filter(&wanted))
    }

    /// Blocks until the add-on has worked off everything it was told so far, and the app has heard
    /// what it said.
    pub fn settle(&self) {
        let (view, about) = (self.views.fetch_add(1, Ordering::Relaxed), About::None);
        self.app.shows(view, &self.page_of(&Place::Settings), about);
        self.board.until("an answer", |now| (now.answered >= view).then_some(()));
        self.app.sends(&ToHost::Hide(ViewId(view)));
    }

    /// Blocks until the host has handed on what the add-on said to the last message as well: its core
    /// takes the second view up after that.
    fn arrives(&self) {
        self.settle();
        self.settle();
    }

    /// Whether the storage's engine runs, or comes now: the add-on named a place.
    pub fn has_storage(&self) -> bool {
        self.settle();
        let mut is_there = false;
        self.board.until("the storage", |now| {
            is_there = now.addon.storage.is_some();
            (is_there || !now.is_placed).then_some(())
        });
        if is_there {
            self.app.reaches();
        } else if let Some(recorder) = &self.recorder {
            // What the one that ended heard does not count for the next.
            recorder.begin_anew();
        }
        is_there
    }

    /// Blocks until the storage has worked off everything it was told, by the add-on too.
    pub fn rests(&self) {
        // What the storage said may change what the add-on asks of it.
        for _ in 0..2 {
            if self.app.is_connected() || self.has_storage() {
                self.clock.wait_rest(self.reports());
            }
            self.arrives();
        }
    }

    /// Lets `seconds` of the clock pass, the recorder reporting each.
    pub fn pass(&self, seconds: u32) {
        self.arrives();
        self.has_storage();
        for _ in 0..seconds {
            self.clock.advance(TimeSpan::from_secs(1));
            if let Some(recorder) = self.recorder.as_ref().filter(|_| self.app.is_connected()) {
                recorder.report();
            }
            self.rests();
        }
    }

    fn reports(&self) -> u64 {
        self.recorder.as_ref().map_or(self.ended_reports, Recorder::reports)
    }

    /// The recorder says `state` from now on, and the storage has heard it.
    pub fn recorder_says(&self, state: &RecorderState) {
        self.recorder.as_ref().expect(OWN).says(state);
        self.rests();
    }

    /// Lets the storage hear that no game runs, for longer than the gate asks.
    pub fn open_the_gate(&self) {
        waits_for("the recorder is asked");
        self.recorder.as_ref().expect(OWN).is_asked();
        self.recorder_says(&RecorderState::WaitingForGame);
        self.pass(62);
    }

    /// Lets the storage, which has something to send, see its line quiet for longer than that gate
    /// asks.
    pub fn quiet_the_line(&self) {
        self.pass(32);
    }

    /// Runs the storage's action `action` on `clip`; its job's number.
    pub fn invoke(&self, action: &str, clip: u128) -> u64 {
        let job = self.jobs.fetch_add(1, Ordering::Relaxed);
        let clip = Some(clip_id(clip).to_string());
        self.send(&ToStorage::Invoke { job, action: action.to_owned(), clip });
        job
    }

    pub fn send(&self, message: &ToStorage) {
        self.app.asks(message);
    }

    /// The entries of the add-on in the menu of `clip`, and the view they are in.
    pub fn menu(&self, clip: u128) -> (u64, Vec<MenuEntry>) {
        let view = self.views.fetch_add(1, Ordering::Relaxed);
        let before = self.open_menu.swap(view, Ordering::Relaxed);
        self.app.sends(&ToHost::Hide(ViewId(before)));
        self.app.shows(view, &self.page_of(&Place::ClipMenu), About::Clips(vec![its_id(clip)]));
        let entries = self.board.until("the menu", |now| {
            let (.., entries) = now.menus.iter().find(|(own, ..)| *own == view)?;
            Some(entries.clone())
        });
        (view, entries)
    }

    /// Picks the entry `labels` lead to in the menu of `clip`.
    pub fn picks(&self, labels: &[&str], clip: u128) {
        let (view, entries) = self.menu(clip);
        let mut all = &entries[..];
        let mut action = None;
        for label in labels {
            let entry = all.iter().find(|entry| entry.label == *label);
            let entry = entry.unwrap_or_else(|| panic!("no {label} in {all:?}"));
            assert_eq!(entry.disabled_because, None, "{label}");
            (all, action) = (&entry.entries, entry.action);
        }
        let revision = self.board.now().menus.iter().find(|own| own.0 == view).expect(OWN).1;
        let action = action.expect("the entry does something");
        let (view, value) = (ViewId(view), Value::None);
        self.app.sends(&ToHost::Act { view, revision, action, value, cause: Cause::User });
    }

    /// The app read files of clip 1 anew, and the add-on has heard so.
    pub fn files_changed(&self) {
        let _open = self.menu(1);
        self.settle();
        // With a clip nobody has, which tells this word from one of the storage's.
        let mark = its_id(1_000_000 + u128::from(self.views.fetch_add(1, Ordering::Relaxed)));
        self.app.sends(&ToHost::ClipsChanged(vec![its_id(1), mark]));
        self.board.until("the clip", |now| now.changed_clips.contains(&mark).then_some(()));
        self.settle();
    }

    /// Shows the card of `clip` from now on ([`Running::badge`]).
    pub fn watch_card(&self, clip: u128) {
        let view = self.views.fetch_add(1, Ordering::Relaxed);
        self.app.shows(view, &self.page_of(&Place::Card), About::Clips(vec![its_id(clip)]));
    }

    /// Blocks until the card's badge reads as `wanted`, past everything before that.
    pub fn badge(&self, wanted: impl Fn(&Option<String>) -> bool) {
        self.board.until("the card", |now| {
            while let Some(badge) = now.badges.pop_front() {
                if wanted(&badge) {
                    return Some(());
                }
            }
            None
        });
    }

    /// The next line the user reads.
    pub fn told(&self) -> String {
        self.board.until("a line", |now| now.told.pop_front())
    }

    /// The next text on the clipboard.
    pub fn copied(&self) -> String {
        self.board.until("a copied text", |now| now.copied.pop_front())
    }

    /// The first message `pick` takes, past every other.
    pub fn message<T>(&self, what: &str, pick: impl Fn(&FromStorage) -> Option<T>) -> T {
        self.board.until(what, |now: &mut Now| {
            while let Some(said) = now.said.pop_front() {
                if let Some(picked) = pick(&said) {
                    return Some(picked);
                }
            }
            assert!(!now.is_gone, "{what}: the storage left; the page: {:?}", now.model());
            None
        })
    }

    /// Blocks until the storage said that the sidecar of `clip` changed.
    pub fn changed(&self, clip: u128) {
        self.all_changed([clip]);
    }

    /// Blocks until the storage said so of every one of `clips`, in any order: they go up side by
    /// side.
    pub fn all_changed(&self, clips: impl IntoIterator<Item = u128>) {
        let mut left: Vec<String> =
            clips.into_iter().map(|clip| clip_id(clip).to_string()).collect();
        while !left.is_empty() {
            let changed = self.message("the clip changes", |message| match message {
                FromStorage::ClipChanged { clip } => Some(clip.clone()),
                _ => None,
            });
            left.retain(|clip| *clip != changed);
        }
    }

    /// The sentence `job` ended with; `Err` when it failed.
    pub fn done(&self, job: u64) -> Result<Option<String>, String> {
        self.message("the job ends", |message| match message {
            FromStorage::Done { job: done, sentence, .. } if *done == job => {
                Some(Ok(sentence.clone()))
            }
            FromStorage::Failed { job: done, sentence } if *done == job => {
                Some(Err(sentence.clone()))
            }
            _ => None,
        })
    }

    /// What `job` did to the clip; `Err` when it failed.
    pub fn outcome(&self, job: u64) -> Result<Outcome, String> {
        self.message("the job ends", |message| match message {
            FromStorage::Done { job: done, outcome, .. } if *done == job => Some(Ok(*outcome)),
            FromStorage::Failed { job: done, sentence } if *done == job => {
                Some(Err(sentence.clone()))
            }
            _ => None,
        })
    }

    /// How long the storage at rest would sleep in the product.
    pub fn sleeps(&self) -> Option<TimeSpan> {
        self.rests();
        self.clock.sleeps()
    }

    /// Blocks until the storage rests and would sleep at most `span` in the product.
    pub fn looks_within(&self, span: TimeSpan) {
        waits_for("the storage looks again soon");
        self.clock.wait_sleep(|rest| rest.is_some_and(|own| own <= span));
    }

    /// The recorder ends.
    pub fn end_recorder(&mut self) {
        self.ended_reports = self.reports();
        drop(self.recorder.take());
    }

    /// Another recorder starts on the pipe of the one that ended, and the storage finds it in the
    /// `seconds` that pass and hears that no game runs.
    pub fn start_recorder(&mut self, seconds: u32) {
        let state = RecorderState::WaitingForGame;
        let before = self.ended_reports;
        self.recorder = Some(Recorder::start(&self.recorder_pipe, state.clone(), before));
        self.pass(seconds);
        self.recorder.as_ref().expect(OWN).is_asked();
        self.recorder_says(&state);
    }

    /// The app speaks another language.
    pub fn speaks(&self, tag: &str) {
        self.app.sends(&ToHost::Language(tag.to_owned()));
    }

    /// Ends the host and waits for its end.
    pub fn stop(mut self) {
        drop(self.host.take());
    }
}
