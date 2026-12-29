//! The host's state and the one thread that changes it ([`Core`]). Everything that happens is an
//! [`Event`] in one queue: a message of the app, something an add-on said, work that ended. So no
//! state needs a lock, and what comes first is done first.
//!
//! - **An add-on is started at the first thing it is needed for** ([`Core::wake`]) and rests again
//!   when nothing of it is left to look at or to wait for ([`Core::may_rest`]).
//! - **It ends as a whole**: its open operations are cancelled, its jobs leave the list, its
//!   questions to the user close. When a view of it is open it starts again at once, since the
//!   view is a need; three ends by itself within [`FAULTS_IN`] pause it until the user switches it
//!   on again.
//! - **A ticket is used once**: an add-on that gives a second operation the number of an open one
//!   is ended like one that trapped, since nobody could say any more which of them is meant.
//! - **What needs the user goes back to them**: a question comes up in the window of the click
//!   behind it, a click opens one thing outside of Backspin, and a video nobody clicked for waits
//!   while a game runs ([`Core::hold`]).
//! - **Shipped add-ons come first** where one is asked by name of what it does ([`Core::reader`],
//!   [`Core::provider`]): a stranger's never takes a game or an interface from ours.
//! - **Permissions are checked here**, before anything starts, in `permission`; an address with a
//!   secret in it is known only when the request is built, and is checked there (`http`).
//! - **The host ends** [`LINGER`] after its last client left, unless an add-on that is on works in
//!   the background.

mod storage;
mod times;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use backspin_contract::clip::{ClipId, Time};
use backspin_contract::link::{
    About, AddonState, Answered, Condition, FromHost, GAME_ASK, GAME_INTERFACE, JobState, ToHost,
    Who,
};
use backspin_contract::message::{Changed, FromAddon, GameRun, ToAddon, ViewId, topic};
use backspin_contract::op::{ClipOp, Fault, FaultKind, MediaOp, Op, RecorderOp, Target};
use backspin_contract::package::{CLIP_SETTINGS, Package, Permission};
use backspin_contract::{Blob, CONTRACT, answer, decode, encode};
use bsp_i18n::t;
use bsp_ipc::{ClientId, FromClient};
use bsp_model::time::{Clock as _, QpcClock, TimeSpan, Timestamp};
use bsp_store::AppPaths;
use bsp_store::packages::{self, Choice, Choices, Found};

use crate::Secrets;
use crate::core::times::{Due, Times};
use crate::files;
use crate::keep::{self, By, Keep};
use crate::library::{ClipsChanged, Librarian, fault};
use crate::net::http;
use crate::net::offer;
use crate::net::places::Places;
use crate::permission::{self, Hosts};
use crate::runner::clicks::Click;
use crate::runner::mail::{Letter, Mail};
use crate::runner::{Life, Run, Shared, Usage};
use crate::seams::MediaWork;
use crate::sign_in;
use crate::takeover::Taken;
use crate::work::{Cancel, Key, Lanes, Pool, Work};

pub use storage::Storages;
pub(crate) use storage::{STORAGE, Stored};

/// So many ends by itself within [`FAULTS_IN`] pause an add-on.
const FAULTS: usize = 3;
const FAULTS_IN: TimeSpan = TimeSpan::from_secs(600);
/// Operations one add-on may have open.
const MOST_OPEN: usize = 512;
/// How long the host stays without a client: an app that is started again finds it as it was.
const LINGER: Duration = Duration::from_secs(20);
/// Clicks of the user an add-on may still open something for. Our own bound.
const MOST_OPENINGS: usize = 16;
/// Events done before the clients hear how things stand and the core looks at its times.
const TURN: usize = 256;
/// The interfaces that are Backspin's own.
const OUR_INTERFACES: &str = "backspin.";

/// Something that happened.
pub(crate) enum Event {
    Client(ClientId, FromClient<ToHost>),
    /// An add-on is up and has said what it adds.
    Began {
        addon: String,
        run: u64,
    },
    /// What an add-on wants, apart from what it shows and keeps.
    Said {
        addon: String,
        run: u64,
        /// The click behind it.
        by: Option<Click>,
        said: Vec<FromAddon>,
    },
    /// An add-on shows nothing and is done with every letter up to this one.
    Quiet {
        addon: String,
        run: u64,
        until: u64,
    },
    /// A start of an add-on is over; without a reason because the host closed it.
    Ended {
        addon: String,
        run: u64,
        why: Option<String>,
    },
    /// Work for an add-on ended or goes on.
    Finished {
        key: Key,
        result: Result<Blob, Fault>,
    },
    Progress {
        key: Key,
        data: Blob,
    },
    /// An add-on's own picture is another one now, or gone.
    PictureKept {
        addon: String,
        name: String,
    },
    /// Work needs the user's word.
    AskToSend {
        key: Key,
        clips: Vec<ClipId>,
        bytes: u64,
        to: String,
        answer: Sender<Result<Blob, Fault>>,
    },
    /// Work needs the app.
    AskApp {
        key: Key,
        op: Op,
        answer: Sender<Result<Blob, Fault>>,
    },
    /// A sign-in of the add-on began or ended.
    SecretChanged(String),
    /// A storage said where its clips go (`storage`).
    Declared {
        addon: String,
        run: u64,
        content: Blob,
    },
    /// A storage does something else now, or (not `is_up`) its engine ended.
    Stored {
        addon: String,
        is_up: bool,
    },
    /// The storage of a removed add-on ended.
    StorageGone(String),
    /// A storage needs an address its add-on signs.
    Sign {
        addon: String,
        method: String,
        args: Blob,
        answer: SyncSender<Result<Blob, Fault>>,
    },
    /// The user let the add-on send clips there (`http`, Where clips go).
    Destination {
        addon: String,
        place: String,
    },
    Clips(ClipsChanged),
    /// What the user set for a clip did not get into its file.
    NotKept {
        addon: String,
        text: String,
    },
    /// A package the client asked for lies in its place, or why it does not.
    Installed {
        client: ClientId,
        result: Result<Box<Found>, String>,
    },
    /// A run of a game is over, and its clips are in the library.
    Over(GameRun),
    /// The host shall end.
    Stop,
}

/// An add-on as the host has it.
struct Own {
    found: Found,
    package: Arc<Package>,
    /// The ids of the games it brings.
    games: Vec<String>,
    choice: Choice,
    /// The permissions the user took back, for its thread.
    refused: Arc<RwLock<Vec<Permission>>>,
    places: Arc<Places>,
    keep: Arc<Keep>,
    usage: Arc<Usage>,
    /// What its storage does.
    stored: Stored,
    /// Its start, while it runs.
    up: Option<Up>,
    condition: Condition,
    /// When it ended by itself.
    faults: VecDeque<Timestamp>,
}

impl Own {
    /// What its requests go by.
    fn for_requests(&self) -> http::Own {
        http::Own {
            keep: Arc::clone(&self.keep),
            hosts: Hosts::of(&self.package, &self.choice.refused),
            places: Arc::clone(&self.places),
        }
    }
}

struct Up {
    run: u64,
    mail: Arc<Mail>,
    life: Arc<Life>,
    has_clips: Arc<AtomicBool>,
    /// The clicks it has opened nothing for yet.
    openings: VecDeque<u64>,
}

/// An open view: which add-on shows what in it, about what.
struct Open {
    client: ClientId,
    addon: String,
    contribution: String,
    about: About,
}

/// An operation an add-on waits for, and the click behind it.
struct Opened {
    doing: Doing,
    by: Option<Click>,
}

/// What an open operation is.
enum Doing {
    /// Work on a thread, or a change of the library, which nothing stops half way.
    Work(Arc<Cancel>),
    /// A video nobody waits for, with what to begin again after a game.
    Media(Arc<Cancel>, MediaOp),
    /// The same, waiting for the end of the game.
    Held(MediaOp),
    /// A question the app has.
    Asked(u64),
    Sleep(Due),
    /// A line in the activity list.
    Job(u64),
    /// Another add-on answers it.
    Call(u64),
    /// The recorder does it, under this name (`FromHost::Order`).
    Order(String),
}

/// Who waits for the app's answer.
enum Asker {
    Addon(Key),
    Confirm(Key),
    Work(Key, Sender<Result<Blob, Fault>>),
    /// Whether clips may go to the place of this add-on's storage.
    Place(String),
}

struct Ask {
    asker: Asker,
    client: ClientId,
}

/// Who waits for the answer of an add-on.
enum Caller {
    Addon(Key),
    /// The recorder, with its number for the question.
    Recorder(ClientId, u64),
    /// The add-on's own storage.
    Storage(SyncSender<Result<Blob, Fault>>),
}

/// A call of an add-on's interface.
struct Call {
    caller: Caller,
    provider: String,
}

enum Then {
    Wake(Key),
    /// Ends the host if nobody came back since.
    Leave,
}

/// What the core is made of.
pub(crate) struct Parts {
    pub(crate) paths: AppPaths,
    pub(crate) programs: PathBuf,
    pub(crate) shared: Arc<Shared>,
    pub(crate) librarian: Librarian,
    pub(crate) events: Sender<Event>,
    pub(crate) secrets: Secrets,
    pub(crate) media: Arc<dyn MediaWork>,
    pub(crate) storages: Option<Storages>,
    /// Whether the host stays although nobody is there.
    pub(crate) stays: bool,
}

pub(crate) struct Core {
    parts: Parts,
    lanes: Lanes,
    addons: BTreeMap<String, Own>,
    clients: HashMap<ClientId, Option<Who>>,
    /// By the host's own number.
    views: HashMap<ViewId, Open>,
    /// The host's number of a client's view.
    view_of: HashMap<(ClientId, ViewId), ViewId>,
    open: HashMap<Key, Opened>,
    asks: HashMap<u64, Ask>,
    jobs: BTreeMap<u64, (Key, JobState)>,
    calls: HashMap<u64, Call>,
    /// What the recorder does right now, by the orders' names.
    orders: HashMap<String, Key>,
    /// The storages of add-ons, by the add-on.
    storages: HashMap<String, storage::Kept>,
    /// The storages of removed add-ons that have not ended yet.
    going: HashSet<String>,
    /// The storages taken over from the programs before them, until the choices with them are on
    /// the disk; `None` where nothing was.
    taken: BTreeMap<String, Option<Taken>>,
    /// The sign-in each add-on waits for.
    signing: HashMap<String, Key>,
    /// The host ends: a storage gets no more addresses.
    is_ending: Arc<AtomicBool>,
    times: Times<Then>,
    /// When the host ends, while nobody is there.
    leaves: Option<Due>,
    /// Every game that runs, the one in front first.
    games: Vec<GameRun>,
    /// Runs that are over, until their last clips are in the library.
    ending: Vec<GameRun>,
    /// The click behind what an add-on says, while it is read ([`Core::said`]).
    behind: Option<Click>,
    /// Starts that were closed and whose threads have not ended yet.
    leaving: HashSet<(String, u64)>,
    /// The folders of removed add-ons, until nothing of them runs ([`Core::clear_away`]).
    removed: HashMap<String, PathBuf>,
    /// Packages on their way into the user's folder.
    installing: usize,
    /// The last number given: a start, a view, a question, a job, a call.
    number: u64,
    is_told_addons: bool,
    is_told_jobs: bool,
    is_over: bool,
}

pub(crate) fn clock() -> Timestamp {
    QpcClock.now()
}

fn clear_folder(id: &str, folder: &Path) {
    if let Err(error) = std::fs::remove_dir_all(folder) {
        tracing::error!("{id} was not removed whole: {error}");
    }
}

impl Core {
    pub(crate) fn new(parts: Parts) -> Self {
        Self {
            parts,
            lanes: Lanes::default(),
            addons: BTreeMap::new(),
            clients: HashMap::new(),
            views: HashMap::new(),
            view_of: HashMap::new(),
            open: HashMap::new(),
            asks: HashMap::new(),
            jobs: BTreeMap::new(),
            calls: HashMap::new(),
            orders: HashMap::new(),
            storages: HashMap::new(),
            going: HashSet::new(),
            taken: BTreeMap::new(),
            signing: HashMap::new(),
            is_ending: Arc::default(),
            times: Times::default(),
            leaves: None,
            games: Vec::new(),
            ending: Vec::new(),
            behind: None,
            leaving: HashSet::new(),
            removed: HashMap::new(),
            installing: 0,
            number: 0,
            is_told_addons: true,
            is_told_jobs: true,
            is_over: false,
        }
    }

    /// Runs until the host shall end.
    pub(crate) fn run(mut self, events: &Receiver<Event>) {
        self.find_addons();
        self.start_background();
        self.leave_later();
        while !self.is_over {
            let Some(event) = self.next(events) else { continue };
            self.take(event);
            // What waits already is done before anybody is told how things stand.
            for event in events.try_iter().take(TURN) {
                self.take(event);
            }
            self.tell();
        }
        let ids: Vec<String> = self.addons.keys().cloned().collect();
        for id in ids {
            self.close(&id);
        }
        self.end_storages(events);
        // Whatever still runs ends with this program.
        for (id, folder) in std::mem::take(&mut self.removed) {
            clear_folder(&id, &folder);
        }
    }

    /// The next event; `None` when a time came first, whose work is done then.
    fn next(&mut self, events: &Receiver<Event>) -> Option<Event> {
        let Some(left) = self.times.wait(clock()) else { return events.recv().ok() };
        if !left.is_zero() {
            match events.recv_timeout(left) {
                Ok(event) => return Some(event),
                Err(RecvTimeoutError::Disconnected) => return Some(Event::Stop),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        match self.times.take(clock()) {
            Some(Then::Wake(key)) => self.finish(&key, Ok(Blob::default())),
            Some(Then::Leave) => self.leave(),
            None => {}
        }
        None
    }

    fn next_number(&mut self) -> u64 {
        self.number += 1;
        self.number
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Client(client, FromClient::Command(message)) => self.told(client, message),
            Event::Client(client, FromClient::Gone) => self.gone(client),
            Event::Began { addon, run } => {
                if let Some(own) = self.current(&addon, run) {
                    own.condition = Condition::Working;
                    self.is_told_addons = false;
                }
            }
            Event::Said { addon, run, by, said } => self.said(&addon, run, by, said),
            Event::Quiet { addon, run, until } => {
                if self.may_rest(&addon, run, until) {
                    self.close(&addon);
                }
            }
            Event::Ended { addon, run, why } => {
                let start = (addon, run);
                if self.leaving.remove(&start) {
                    self.clear_away(&start.0);
                } else {
                    self.ended(&start.0, run, why, true);
                }
            }
            Event::Finished { key, result } => self.finish(&key, result),
            Event::NotKept { addon, text } => self.not_kept(&addon, &io::Error::other(text)),
            Event::Progress { key, data } => {
                if self.open.contains_key(&key) {
                    self.mail(&key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            Event::PictureKept { addon, name } => {
                self.everyone(&FromHost::PictureKept { addon, name });
            }
            Event::AskToSend { key, clips, bytes, to, answer } => {
                if self.open.contains_key(&key) {
                    self.ask_to_send(key, clips, bytes, to, answer);
                }
            }
            Event::AskApp { key, op, answer } => {
                if self.open.contains_key(&key) {
                    self.ask_for_work(key, op, answer);
                }
            }
            Event::SecretChanged(addon) => {
                self.changed(&addon, Changed::Settings);
                self.storage_changed(&addon);
            }
            Event::Declared { addon, run, content } => {
                if self.current(&addon, run).is_some() {
                    self.declared(&addon, &content);
                }
            }
            Event::Stored { addon, is_up } => self.stored(&addon, is_up),
            Event::StorageGone(addon) => self.storage_gone(&addon),
            Event::Sign { addon, method, args, answer } => {
                self.sign(&addon, method, args, answer);
            }
            Event::Destination { addon, place } => {
                if let Some(own) = self.addons.get_mut(&addon) {
                    own.choice.destinations.insert(place);
                    self.save_choices();
                }
            }
            Event::Clips(changed) => self.clips_changed(changed),
            Event::Installed { client, result } => self.installed(client, result),
            Event::Over(run) => self.over(&run),
            Event::Stop => self.is_over = true,
        }
    }

    // The packages.

    fn find_addons(&mut self) {
        let (choices, note) = Choices::load(&self.parts.paths, true);
        if let Some(note) = note {
            tracing::warn!("The switches of the add-ons start over: {note:?}");
        }
        let (mut choices, done) = (choices.addons, choices.taken_over);
        let mut new = Vec::new();
        for found in packages::find(&self.parts.paths, &self.parts.programs) {
            let choice = choices.remove(&found.package.id);
            if choice.is_none() {
                new.push(found.package.id.clone());
            }
            self.put(found, choice.unwrap_or_default());
        }
        self.take_over(&new, &done);
    }

    /// Takes a package in, in the place of the one of its id.
    fn put(&mut self, found: Found, choice: Choice) {
        let id = found.package.id.clone();
        self.close(&id);
        // It was installed again.
        self.removed.remove(&id);
        self.parts.shared.pictures.package(&id, &found.folder);
        let keep = Keep::open(&self.parts.paths, &found.package, (self.parts.secrets)(&id));
        let condition = match &found.problem {
            Some(why) => Condition::Cannot(why.clone()),
            None => Condition::Resting,
        };
        let own = Own {
            games: found.package.setup.games.iter().filter_map(|game| game_id(game)).collect(),
            refused: Arc::new(RwLock::new(choice.refused.clone())),
            places: Arc::new(Places::of(choice.destinations.clone())),
            package: Arc::new(found.package.clone()),
            found,
            choice,
            keep: Arc::new(keep),
            usage: Arc::default(),
            stored: Arc::default(),
            up: None,
            condition,
            faults: VecDeque::new(),
        };
        self.addons.insert(id.clone(), own);
        self.bind_storage(&id);
        self.is_told_addons = false;
    }

    fn save_choices(&mut self) {
        // Those of an add-on that is not there now stay: it may be back tomorrow.
        let (mut choices, _) = Choices::load(&self.parts.paths, false);
        for (id, own) in &self.addons {
            choices.addons.insert(id.clone(), own.choice.clone());
        }
        choices.taken_over.extend(self.taken.keys().cloned());
        match choices.save(&self.parts.paths) {
            Ok(()) => self.clear_taken(),
            Err(error) => tracing::error!("The switches of the add-ons were not saved: {error}"),
        }
        self.is_told_addons = false;
    }

    /// Whether the user wants it and it can run.
    fn is_on(&self, id: &str) -> bool {
        self.addons
            .get(id)
            .is_some_and(|own| own.choice.is_on(&own.found) && own.found.problem.is_none())
    }

    fn start_background(&mut self) {
        let works = |own: &Own| own.package.setup.works_in_background;
        let all = self.addons.iter().filter(|(id, own)| works(own) && self.is_on(id));
        let ids: Vec<String> = all.map(|(id, _)| id.clone()).collect();
        for id in ids {
            self.start(&id);
        }
    }

    // Starting and ending.

    fn current(&mut self, addon: &str, run: u64) -> Option<&mut Own> {
        let own = self.addons.get_mut(addon)?;
        own.up.as_ref().is_some_and(|up| up.run == run).then_some(own)
    }

    /// Gives an add-on something, and starts it for it when it does not run.
    fn wake(&mut self, id: &str, letter: Letter) {
        if let Some(mail) = self.start(id) {
            mail.send(letter);
        }
    }

    /// Its mail, once it runs; `None` for one that is off, paused, or has no code.
    fn start(&mut self, id: &str) -> Option<Arc<Mail>> {
        let is_on = self.is_on(id);
        let own = self.addons.get_mut(id)?;
        if let Some(up) = &own.up {
            return Some(Arc::clone(&up.mail));
        }
        if !is_on || !own.package.has_code || matches!(own.condition, Condition::Paused(_)) {
            return None;
        }
        self.number += 1;
        let run = self.number;
        let mail = Arc::new(Mail::default());
        let (life, has_clips) = (Arc::<Life>::default(), Arc::<AtomicBool>::default());
        let storage = Arc::clone(&own.package);
        let start = Run {
            package: Arc::clone(&own.package),
            folder: own.found.folder.clone(),
            is_ours: own.found.is_ours,
            keep: Arc::clone(&own.keep),
            refused: Arc::clone(&own.refused),
            stored: Arc::clone(&own.stored),
            inputs: Mutex::default(),
            usage: Arc::clone(&own.usage),
            mail: Arc::clone(&mail),
            life: Arc::clone(&life),
            has_clips: Arc::clone(&has_clips),
            shared: Arc::clone(&self.parts.shared),
            events: self.parts.events.clone(),
            run,
        };
        if let Err(error) = start.start() {
            tracing::error!("{id} did not start: {error}");
            return None;
        }
        let openings = VecDeque::new();
        own.up = Some(Up { run, mail: Arc::clone(&mail), life, has_clips, openings });
        if let Some(letter) = self.storage_letter(&storage) {
            mail.send(letter);
        }
        Some(mail)
    }

    /// Whether an add-on that is done with everything up to `until` may rest: no view of it is open
    /// and no operation, nobody waits for its answer, no game it brings runs, and it does not work
    /// in the background. Its `State` goes with it, what it saved stays.
    fn may_rest(&self, id: &str, run: u64, until: u64) -> bool {
        let Some(own) = self.addons.get(id) else { return false };
        let is_done =
            own.up.as_ref().is_some_and(|up| up.run == run && up.mail.is_quiet_since(until));
        let runs = self.games.iter().chain(&self.ending).any(|run| own.games.contains(&run.game));
        is_done
            && !runs
            && !own.package.setup.works_in_background
            && !self.views.values().any(|open| open.addon == id)
            && !self.open.keys().any(|key| key.addon == id)
            && !self.calls.values().any(|call| call.provider == id)
    }

    /// Ends a start and everything that belongs to it.
    fn close(&mut self, id: &str) {
        let Some(own) = self.addons.get_mut(id) else { return };
        let Some(up) = own.up.take() else { return };
        // From here on nothing it still does counts, and only then may another start begin.
        up.life.end();
        up.mail.close();
        self.leaving.insert((id.to_owned(), up.run));
        own.usage.memory.store(0, Ordering::Relaxed);
        if !matches!(own.condition, Condition::Cannot(_)) {
            own.condition = Condition::Resting;
        }
        self.is_told_addons = false;
        for (view, open) in self.views.iter().filter(|(_, open)| open.addon == id) {
            self.parts.shared.windows.forget(open.client, *view);
        }
        self.drop_open(id, up.run);
    }

    /// Cancels what a start had open.
    fn drop_open(&mut self, id: &str, run: u64) {
        let is_its = |key: &Key| key.addon == id && key.run == run;
        let keys: Vec<Key> = self.open.keys().filter(|key| is_its(key)).cloned().collect();
        for key in keys {
            self.cancel(&key);
        }
        // Whoever called it hears that nobody answers.
        let calls: Vec<(u64, Call)> =
            self.calls.extract_if(|_, call| call.provider == id).collect();
        for (_, call) in calls {
            // It may have done it already.
            let text = "The add-on that does this stopped";
            self.returned(call.caller, Err(fault(FaultKind::Lost, text)));
        }
        self.parts.media.forget(id);
        self.to_recorder(&FromHost::Silent(id.to_owned()));
    }

    /// A start is over by its own fault. `is_thread_over`: that is its thread's last word; else
    /// the core ends it, and that word is still to come.
    fn ended(&mut self, id: &str, run: u64, why: Option<String>, is_thread_over: bool) {
        if self.current(id, run).is_none() {
            return;
        }
        self.close(id);
        if is_thread_over {
            self.leaving.remove(&(id.to_owned(), run));
        }
        let why = why.unwrap_or_else(|| "it ended".to_owned());
        tracing::error!("{id} stopped: {why}");
        let Some(own) = self.addons.get_mut(id) else { return };
        let now = clock();
        own.faults.push_back(now);
        own.faults.retain(|at| now.since(*at) < FAULTS_IN);
        let is_paused = own.faults.len() >= FAULTS;
        own.condition = if is_paused { Condition::Paused(why) } else { Condition::Stopped(why) };
        self.is_told_addons = false;
        for open in self.views.iter().filter(|(_, open)| open.addon == id) {
            let (view, open) = open;
            if let Some(own) = self.parts.shared.windows.own(*view) {
                self.send(open.client, &FromHost::Resting(own));
            }
        }
        if !is_paused {
            self.start_needed(id);
        }
    }

    /// Starts an add-on that somebody needs right now: it works in the background, or a view of
    /// it is open.
    fn start_needed(&mut self, id: &str) {
        if self.addons.get(id).is_some_and(|own| own.package.setup.works_in_background) {
            self.start(id);
        }
        self.show_again(id);
    }

    /// Shows every open view of an add-on anew, which starts it.
    fn show_again(&mut self, id: &str) {
        let own = self.views.iter().filter(|(_, open)| open.addon == id);
        let letters: Vec<Letter> = own.map(|(view, open)| show(*view, open, false)).collect();
        for letter in letters {
            self.wake(id, letter);
        }
    }

    // The app.

    fn send(&self, client: ClientId, message: &FromHost) {
        if let Err(error) = self.parts.shared.windows.app.send(client, message) {
            tracing::debug!("a message had nobody to go to: {error}");
        }
    }

    fn everyone(&self, message: &FromHost) {
        for (&client, _) in self.clients.iter().filter(|(_, who)| who.is_some()) {
            self.send(client, message);
        }
    }

    /// The window of a click while it is there, else the newest.
    fn window(&self, by: Option<Click>) -> Option<ClientId> {
        let own = by.map(|click| click.window);
        own.filter(|own| self.clients.get(own) == Some(&Some(Who::App)))
            .or_else(|| self.newest(Who::App))
    }

    /// The window an open operation belongs to.
    fn window_of(&self, key: &Key) -> Option<ClientId> {
        self.window(self.open.get(key).and_then(|own| own.by))
    }

    /// The newest one: a program that was started again is there before the old one is gone.
    fn newest(&self, who: Who) -> Option<ClientId> {
        let own = self.clients.iter().filter(|(_, own)| **own == Some(who));
        own.map(|(client, _)| *client).max()
    }

    fn to_recorder(&self, message: &FromHost) {
        if let Some(recorder) = self.newest(Who::Recorder) {
            self.send(recorder, message);
        }
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each message")]
    fn told(&mut self, client: ClientId, message: ToHost) {
        // A program says first who it is; one of another contract never gets that far.
        if !self.clients.contains_key(&client) && !matches!(message, ToHost::Hello { .. }) {
            return;
        }
        match message {
            ToHost::Hello { who, contract } => self.hello(client, who, contract),
            ToHost::Show { view, addon, contribution, about } => {
                self.show(client, view, Open { client, addon, contribution, about });
            }
            ToHost::Hide(view) => {
                if let Some(view) = self.view_of.remove(&(client, view)) {
                    self.hide(view);
                }
            }
            ToHost::Act { view, revision, action, value } => {
                let Some(&view) = self.view_of.get(&(client, view)) else { return };
                let Some(id) = self.views.get(&view).map(|open| open.addon.clone()) else { return };
                // An act never starts one: what it means went with the start that drew it.
                if let Some(click) = self.clicked(client, &id) {
                    let act = Letter::Act { click, view, revision, action, value };
                    self.wake(&id, act);
                }
            }
            ToHost::Run { addon, contribution, about } => {
                self.start(&addon);
                if let Some(click) = self.clicked(client, &addon) {
                    self.wake(&addon, Letter::Run { click, contribution, about });
                }
            }
            ToHost::Answer { ask, result } => self.answered(client, ask, result),
            ToHost::Progress { ask, data } => {
                if let Some(Ask { asker: Asker::Addon(key), .. }) = self.asks.get(&ask) {
                    self.mail(key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            ToHost::ClipsChanged(clips) => self.parts.librarian.look(clips),
            ToHost::Switch { addon, is_on } => self.switch(&addon, is_on),
            ToHost::Allow { addon, permission, is_allowed } => {
                if let Some(own) = self.addons.get_mut(&addon) {
                    own.choice.refused.retain(|own| *own != permission);
                    if !is_allowed {
                        own.choice.refused.push(permission);
                    }
                    let refused = own.choice.refused.clone();
                    *own.refused.write().unwrap_or_else(PoisonError::into_inner) = refused;
                    self.save_choices();
                    self.show_again(&addon);
                    self.storage_changed(&addon);
                }
            }
            ToHost::SaveSettings { addon, clip: Some(clip), values, .. } => {
                let op = ClipOp::SetFacts {
                    name: CLIP_SETTINGS.to_owned(),
                    values: vec![(clip, values)],
                };
                let (events, own) = (self.parts.events.clone(), addon.clone());
                self.parts.librarian.change(&addon, op, move |result| {
                    if let Err(Fault { text, .. }) = result {
                        let _ending = events.send(Event::NotKept { addon: own, text });
                    }
                });
            }
            ToHost::SaveSettings { addon, game, clip: None, values } => {
                let Some(own) = self.addons.get(&addon) else { return };
                if let Err(error) = own.keep.change_settings(game.as_deref(), &values, By::User) {
                    self.not_kept(&addon, &error);
                }
                self.changed(&addon, Changed::Settings);
            }
            ToHost::SetSecret { addon, name, value } => {
                let Some(own) = self.addons.get(&addon) else { return };
                if let Err(error) = own.keep.set_secret(&name, value) {
                    self.not_kept(&addon, &error);
                }
                self.changed(&addon, Changed::Settings);
                self.storage_changed(&addon);
            }
            ToHost::CancelJob(job) => self.cancel_job(job),
            ToHost::Install { path } => self.install(client, Path::new(&path)),
            ToHost::Remove { addon } => self.remove(&addon),
            ToHost::Reload { addon } => self.reload(&addon),
            ToHost::Running(runs) => self.games_changed(runs),
            ToHost::Heard { ask, game, data } => self.heard(client, ask, &game, data),
            ToHost::Saved(video) => self.parts.librarian.saved(video.into()),
            ToHost::Began(order) => {
                if let Some(key) = self.orders.get(&order) {
                    let data = answer::RECORDS.write(&true);
                    self.mail(key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            ToHost::Ended { order, result } => {
                if let Some(key) = self.orders.get(&order).cloned() {
                    self.finish(&key, result);
                }
            }
            ToHost::Language(language) => {
                let own = &self.parts.shared.language;
                own.write().unwrap_or_else(PoisonError::into_inner).clone_from(&language);
                self.parts.librarian.speak(language);
                // Their names and titles are in it too.
                self.is_told_addons = false;
                self.everybody_hears(&ToAddon::Changed(Changed::Language));
            }
        }
    }

    /// The user did something of a running add-on; it may open one thing for it.
    fn clicked(&mut self, window: ClientId, id: &str) -> Option<Click> {
        let click = Click { window, number: self.next_number(), is_waited_for: true };
        let up = self.addons.get_mut(id)?.up.as_mut()?;
        up.openings.truncate(MOST_OPENINGS - 1);
        up.openings.push_front(click.number);
        Some(click)
    }

    /// The game's add-on says what the recorder heard means.
    fn heard(&mut self, client: ClientId, ask: u64, game: &str, data: Blob) {
        let caller = Caller::Recorder(client, ask);
        let Some(id) = self.reader(game) else {
            let text = format!("No add-on that is on reads `{game}`");
            return self.returned(caller, Err(fault(FaultKind::Missing, text)));
        };
        let (interface, method) = (GAME_INTERFACE.to_owned(), GAME_ASK.to_owned());
        self.ask_addon(caller, &id, interface, method, data, 0);
    }

    /// The first add-on that is on and `fits`: ours, then the stranger's switched on first.
    fn first(&self, fits: impl Fn(&Own) -> bool) -> Option<String> {
        let own = self.addons.iter().filter(|(id, own)| fits(own) && self.is_on(id));
        let first = own.min_by_key(|(id, own)| (!own.found.is_ours, own.choice.since, *id));
        first.map(|(id, _)| id.clone())
    }

    /// Whoever reads a game. One we bring only our own add-on, also while it is off: what a game says
    /// may hold the user's session with its maker (the report of a VALORANT match).
    fn reader(&self, game: &str) -> Option<String> {
        let brings = |own: &Own| own.games.iter().any(|own| own == game);
        let is_one_of_ours = self.addons.values().any(|own| own.found.is_ours && brings(own));
        self.first(|own| {
            brings(own)
                && (own.found.is_ours || !is_one_of_ours)
                && own.package.setup.provides.iter().any(|own| own == GAME_INTERFACE)
                && permission::allow(&own.package, &own.choice.refused, &Permission::Game).is_ok()
        })
    }

    /// Whoever answers an interface; one of Backspin's own only one of ours.
    fn provider(&self, interface: &str) -> Option<String> {
        self.first(|own| {
            own.package.setup.provides.iter().any(|own| own == interface)
                && (own.found.is_ours || !interface.starts_with(OUR_INTERFACES))
        })
    }

    /// Calls a method of the add-on `id`, which is started for it.
    fn ask_addon(
        &mut self,
        caller: Caller,
        id: &str,
        interface: String,
        method: String,
        args: Blob,
        shape: u64,
    ) {
        let Some(mail) = self.start(id) else {
            let text = format!("The add-on that provides `{interface}` does not run");
            return self.returned(caller, Err(fault(FaultKind::Missing, text)));
        };
        let call = self.next_number();
        let letter = Letter::Message(ToAddon::Call { call, interface, method, args, shape });
        if !mail.send(letter) {
            let text = "The add-on is behind with what it was asked before";
            return self.returned(caller, Err(fault(FaultKind::Busy, text)));
        }
        if let Caller::Addon(key) = &caller {
            self.doing(key, Doing::Call(call));
        }
        self.calls.insert(call, Call { caller, provider: id.to_owned() });
    }

    fn hello(&mut self, client: ClientId, who: Who, contract: u32) {
        if contract != CONTRACT {
            tracing::warn!("{client} speaks contract {contract}, this host {CONTRACT}");
            self.send(client, &FromHost::Welcome { contract: CONTRACT, addons: Vec::new() });
            // After an update the new programs start a host of theirs once this one is gone; an
            // old program that is still there gets nothing from a new host.
            self.is_over |= contract > CONTRACT;
            return;
        }
        let is_app = who == Who::App;
        self.clients.insert(client, Some(who));
        if let Some(due) = self.leaves.take() {
            self.times.cancel(due);
        }
        let addons = self.states();
        self.send(client, &FromHost::Welcome { contract: CONTRACT, addons });
        // Also when there are none: a window may still show those of the host before.
        self.send(client, &FromHost::Jobs(self.job_list()));
        if is_app {
            self.ask_what_waits();
        }
    }

    fn gone(&mut self, client: ClientId) {
        let was = self.clients.remove(&client).flatten();
        if was == Some(Who::Recorder) && self.newest(Who::Recorder).is_none() {
            self.recorder_gone();
        }
        let views: Vec<ViewId> =
            self.views.iter().filter(|(_, open)| open.client == client).map(|(v, _)| *v).collect();
        for view in views {
            self.hide(view);
        }
        self.view_of.retain(|(own, _), _| *own != client);
        let asks: Vec<u64> =
            self.asks.iter().filter(|(_, ask)| ask.client == client).map(|(id, _)| *id).collect();
        for ask in asks {
            if let Some(Ask { asker: Asker::Place(id), .. }) = self.asks.get(&ask) {
                let id = id.clone();
                self.asks.remove(&ask);
                self.unasked(&id);
                continue;
            }
            let text = "Backspin was closed before it was answered";
            self.answered(client, ask, Err(fault(FaultKind::Declined, text)));
        }
        self.leave_later();
    }

    /// What it did for add-ons ended with it, and nobody says any more which game runs.
    fn recorder_gone(&mut self) {
        let keys: Vec<Key> = self.orders.values().cloned().collect();
        for key in keys {
            self.finish(&key, Err(fault(FaultKind::Unreachable, t!("recorder.ended"))));
        }
        self.games_changed(Vec::new());
    }

    fn leave_later(&mut self) {
        if self.clients.is_empty() && !self.parts.stays && self.leaves.is_none() {
            self.leaves = self.times.add(clock(), LINGER, Then::Leave);
        }
    }

    fn leave(&mut self) {
        self.leaves = None;
        let works = |own: &Own| own.package.setup.works_in_background;
        let is_needed = self.addons.iter().any(|(id, own)| works(own) && self.is_on(id));
        // Work somebody started goes on after the window was closed.
        if self.clients.is_empty() && !is_needed {
            if self.jobs.is_empty() { self.is_over = true } else { self.leave_later() }
        }
    }

    fn show(&mut self, client: ClientId, own: ViewId, open: Open) {
        let view = if let Some(view) = self.view_of.get(&(client, own)) {
            *view
        } else {
            let view = ViewId(self.next_number());
            self.view_of.insert((client, own), view);
            view
        };
        self.parts.shared.windows.open(view, client, own);
        let (id, letter) = (open.addon.clone(), show(view, &open, false));
        let before = self.views.insert(view, open);
        if let Some(before) = before.filter(|before| before.addon != id) {
            self.hidden(view, &before.addon);
        }
        self.wake(&id, letter);
    }

    fn hide(&mut self, view: ViewId) {
        self.parts.shared.windows.close(view);
        if let Some(open) = self.views.remove(&view) {
            self.hidden(view, &open.addon);
        }
    }

    fn hidden(&self, view: ViewId, id: &str) {
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Hide(view)));
        }
    }

    fn switch(&mut self, id: &str, is_on: bool) {
        let Some(own) = self.addons.get_mut(id) else { return };
        if is_on && own.choice.is_on != Some(true) {
            own.choice.since = Some(crate::runner::now().0);
        }
        own.choice.is_on = Some(is_on);
        // "Start again" is the same switch.
        own.faults.clear();
        if !matches!(own.condition, Condition::Cannot(_)) {
            own.condition = Condition::Resting;
        }
        self.save_choices();
        if is_on {
            self.start_needed(id);
        } else {
            self.close(id);
            self.no_storage(id);
        }
    }

    fn not_kept(&mut self, id: &str, error: &std::io::Error) {
        tracing::error!("The settings of {id} were not saved: {error}");
        let text = t!("setting.not_saved").to_owned();
        let (addon, what, detail) =
            (id.to_owned(), "settings".to_owned(), format!("{text}: {error}"));
        self.everyone(&FromHost::Failed { addon, what, text, detail });
    }

    /// The add-on hears what changed about it, and the app how it stands.
    fn changed(&mut self, id: &str, changed: Changed) {
        if let Some(up) = self.addons.get(id).and_then(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(ToAddon::Changed(changed)));
        }
        self.is_told_addons = false;
    }

    fn everybody_hears(&self, message: &ToAddon) {
        for up in self.addons.values().filter_map(|own| own.up.as_ref()) {
            up.mail.send(Letter::Message(message.clone()));
        }
    }

    // Packages that come and go.

    fn install(&mut self, client: ClientId, path: &Path) {
        let ours = self.addons.iter().filter(|(_, own)| own.found.is_ours);
        let ours: HashSet<String> = ours.map(|(id, _)| id.clone()).collect();
        let (path, paths) = (path.to_owned(), self.parts.paths.clone());
        let events = self.parts.events.clone();
        self.installing += 1;
        // The host's own work has a share as an add-on has one.
        self.lanes.quick.run("", move || {
            let result = files::install(&path, &paths, |id| ours.contains(id)).map(Box::new);
            let _ending = events.send(Event::Installed { client, result });
        });
    }

    fn installed(&mut self, client: ClientId, result: Result<Box<Found>, String>) {
        self.installing -= 1;
        match result {
            Ok(found) => {
                let id = found.package.id.clone();
                let choice = self.addons.get(&id).map(|own| own.choice.clone()).unwrap_or_default();
                tracing::info!("{id} {} was installed.", found.package.version);
                self.put(*found, choice);
                self.parts.librarian.learn_games();
                self.start_needed(&id);
            }
            Err(text) => {
                let (addon, what, detail) = (String::new(), "install".to_owned(), String::new());
                self.send(client, &FromHost::Failed { addon, what, text, detail });
            }
        }
        let removed: Vec<String> = self.removed.keys().cloned().collect();
        for id in removed {
            self.clear_away(&id);
        }
    }

    fn remove(&mut self, id: &str) {
        let Some(own) = self.addons.get(id) else { return };
        let (is_ours, folder) = (own.found.is_ours, own.found.folder.clone());
        self.switch(id, false);
        if is_ours {
            return;
        }
        self.addons.remove(id);
        self.end_storage(id);
        self.removed.insert(id.to_owned(), folder);
        self.clear_away(id);
        self.is_told_addons = false;
    }

    /// Deletes what a removed add-on leaves, once no thread of it reads there any more, and none
    /// is putting it there again.
    fn clear_away(&mut self, id: &str) {
        let ends = self.going.contains(id) || self.leaving.iter().any(|(own, _)| own == id);
        if self.installing > 0 || ends {
            return;
        }
        let Some(folder) = self.removed.remove(id) else { return };
        self.parts.shared.pictures.forget(id);
        self.parts.shared.codes.forget(id);
        clear_folder(id, &folder);
    }

    fn reload(&mut self, id: &str) {
        let Some(own) = self.addons.get(id) else { return };
        let (folder, is_ours, choice) =
            (own.found.folder.clone(), own.found.is_ours, own.choice.clone());
        if let Some(found) = packages::read(&folder, is_ours) {
            self.put(found, choice);
            self.parts.librarian.learn_games();
        } else {
            tracing::warn!("{id} has no package any more");
        }
        self.start_needed(id);
    }

    // What add-ons want.

    fn said(&mut self, id: &str, run: u64, by: Option<Click>, said: Vec<FromAddon>) {
        let Some(up) = self.current(id, run).and_then(|own| own.up.as_ref()) else { return };
        up.mail.was_read();
        self.behind = by;
        self.does(id, run, said);
        self.behind = None;
    }

    fn does(&mut self, id: &str, run: u64, said: Vec<FromAddon>) {
        let mut recorder = Vec::new();
        for said in said {
            match said {
                FromAddon::Do { ticket, op } => {
                    let key = Key { addon: id.to_owned(), run, ticket };
                    if self.open.contains_key(&key) {
                        let why = format!("it used the ticket {} a second time", ticket.0);
                        return self.ended(id, run, Some(why), false);
                    }
                    self.start_op(key, op, &mut recorder);
                }
                FromAddon::Cancel(ticket) => {
                    self.cancel(&Key { addon: id.to_owned(), run, ticket });
                }
                FromAddon::Publish { topic, data } => {
                    if topic.starts_with("backspin/") {
                        tracing::warn!("{id} told `{topic}`, which only Backspin tells");
                    } else {
                        self.publish(&topic, &data);
                    }
                }
                FromAddon::Returned { call, result } => {
                    let is_its = self.calls.get(&call).is_some_and(|own| own.provider == id);
                    if let Some(own) = is_its.then(|| self.calls.remove(&call)).flatten() {
                        if let Caller::Recorder(client, ask) = own.caller {
                            // What it said in this step and the answer are one.
                            let (addon, ops) = (id.to_owned(), std::mem::take(&mut recorder));
                            let answer = Some(Answered { ask, result });
                            self.send(client, &FromHost::Step { addon, ops, answer });
                        } else {
                            self.step(id, &mut recorder);
                            self.returned(own.caller, result);
                        }
                    }
                }
                FromAddon::Failed { what, text, detail } => {
                    tracing::warn!("{id}: `{what}` failed: {detail}");
                    self.everyone(&FromHost::Failed { addon: id.to_owned(), what, text, detail });
                }
                // For whoever develops it; the log has it already.
                FromAddon::Log { level, text } => {
                    let line = FromHost::Log { addon: id.to_owned(), level, text };
                    let tools = self.clients.iter().filter(|(_, who)| **who == Some(Who::Tool));
                    for (&client, _) in tools {
                        self.send(client, &line);
                    }
                }
                // The first says nothing the package does not; the other never comes this far.
                FromAddon::Setup(_) | FromAddon::Shown { .. } => {}
            }
        }
        self.step(id, &mut recorder);
    }

    /// Gives the recorder what one step of an add-on said, as one.
    fn step(&self, id: &str, ops: &mut Vec<RecorderOp>) {
        if !ops.is_empty() {
            let (addon, ops) = (id.to_owned(), std::mem::take(ops));
            self.to_recorder(&FromHost::Step { addon, ops, answer: None });
        }
    }

    /// Hands the answer of a call to whoever waits for it.
    fn returned(&mut self, caller: Caller, result: Result<Blob, Fault>) {
        match caller {
            Caller::Addon(key) => self.finish(&key, result),
            Caller::Recorder(client, ask) => {
                let (addon, answer) = (String::new(), Some(Answered { ask, result }));
                self.send(client, &FromHost::Step { addon, ops: Vec::new(), answer });
            }
            Caller::Storage(answer) => {
                // It does not wait any more when it was stopped meanwhile.
                let _hung_up = answer.try_send(result);
            }
        }
    }

    /// Tells every add-on that listens to `topic`, and starts those that rest.
    fn publish(&mut self, topic: &str, data: &Blob) {
        let listens = |own: &Own| own.package.setup.listens.iter().any(|own| own == topic);
        let own = self.addons.iter().filter(|(_, own)| listens(own));
        let ids: Vec<String> = own.map(|(id, _)| id.clone()).collect();
        for id in ids {
            let (topic, data) = (topic.to_owned(), data.clone());
            self.wake(&id, Letter::Message(ToAddon::Event { topic, data }));
        }
    }

    /// Starts an operation, or answers it at once. What the recorder is told of a running game
    /// goes to `recorder`, so one step stays together.
    #[expect(clippy::too_many_lines, reason = "one arm for each operation")]
    fn start_op(&mut self, key: Key, op: Op, recorder: &mut Vec<RecorderOp>) {
        let is_opening = matches!(
            op,
            Op::Open(Target::Url(_) | Target::Folder(_)) | Op::Copy(_) | Op::SignIn(_)
        );
        if is_opening && !self.opens(&key.addon) {
            let text = "It may open or copy one thing for each click of the user";
            return self.answer(&key, Err(fault(FaultKind::NotAllowed, text)));
        }
        let Some(own) = self.addons.get(&key.addon) else { return };
        if let Err(refused) = permission::check(&own.package, &own.choice.refused, &own.keep, &op) {
            tracing::warn!("{}: {refused}", key.addon);
            return self.answer(&key, Err(refused));
        }
        if self.open.keys().filter(|open| open.addon == key.addon).count() >= MOST_OPEN {
            let text = "It has too much open already";
            return self.answer(&key, Err(fault(FaultKind::Busy, text)));
        }
        match op {
            Op::Sleep(span) => {
                let after = Duration::from_millis(u64::try_from(span.millis()).unwrap_or(0));
                match self.times.add(clock(), after, Then::Wake(key.clone())) {
                    Some(due) => self.doing(&key, Doing::Sleep(due)),
                    None => {
                        self.answer(&key, Err(fault(FaultKind::Failed, "Nobody waits so long")));
                    }
                }
            }
            Op::SaveSettings { game, value } => {
                let written = own.keep.change_settings(game.as_deref(), &value, By::AddOn);
                self.answer(&key, done(written));
                self.changed(&key.addon, Changed::Settings);
            }
            Op::ForgetSecret { name } => {
                let written = own.keep.set_secret(&name, String::new());
                self.answer(&key, done(written));
                self.changed(&key.addon, Changed::Settings);
                self.storage_changed(&key.addon);
            }
            Op::Clips(op) => self.start_change(key, op),
            Op::Http(request) => {
                let own = own.for_requests();
                let media = Arc::clone(&self.parts.media);
                let shared = Arc::clone(&self.parts.shared);
                self.work(key, move |work| http::send(request, &own, &shared.lines, &*media, work));
            }
            Op::ReadFile { root, path } => {
                let paths = self.parts.paths.clone();
                self.work(key, move |_| files::read_in(&root, &paths, &path));
            }
            Op::ListFiles { root, path } => {
                let paths = self.parts.paths.clone();
                self.work(key, move |_| files::list_in(&root, &paths, &path));
            }
            Op::Offer { file, title } => {
                let media = Arc::clone(&self.parts.media);
                self.work(key, move |work| {
                    offer::serve(&http::path_of(&file, &*media, work)?, &title, work)
                });
            }
            Op::Job { .. } | Op::JobProgress { .. } => self.start_job(&key, op),
            // Giving a file back costs a game nothing, and until then it lies on the drive.
            Op::Media(op) if !self.is_waited_for() && !matches!(op, MediaOp::GiveBack { .. }) => {
                self.hold(key, op);
            }
            Op::Media(op) => {
                let cancel = Arc::new(Cancel::default());
                self.doing(&key, Doing::Work(Arc::clone(&cancel)));
                self.make(key, cancel, op);
            }
            Op::Recorder(op) => self.start_order(&key, op, recorder),
            Op::Storage(op) => self.storage_op(key, op),
            Op::Open(Target::Url(address)) if own.keep.knows_user() => {
                let own = own.for_requests();
                self.work(key, move |work| {
                    own.may_tell(&address, "browser", work)?;
                    work.ask_app(Op::Open(Target::Url(address)))?;
                    Ok(Blob::default())
                });
            }
            Op::SignIn(service) => {
                let own = own.for_requests();
                // The user began anew: the page of the last one leads nowhere.
                if let Some(last) = self.signing.insert(key.addon.clone(), key.clone())
                    && let Some(Opened { doing: Doing::Work(cancel), .. }) = self.open.get(&last)
                {
                    cancel.set();
                }
                self.work(key, move |work| sign_in::sign_in(service, &own, work));
            }
            Op::SignOut { secret } => {
                let own = own.for_requests();
                self.work(key, move |work| {
                    own.keep.sign_out(&secret, &|url| own.may_dial(url));
                    work.send(Event::SecretChanged(work.addon().to_owned()));
                    Ok(Blob::default())
                });
            }
            Op::Call { interface, method, args, shape } => {
                self.call(key, interface, method, args, shape);
            }
            // Its thread kept them already.
            Op::Save { .. } | Op::KeepPicture { .. } => {}
            Op::AskSecret { .. }
            | Op::Confirm { .. }
            | Op::Tell { .. }
            | Op::Open(_)
            | Op::Copy(_)
            | Op::PickFolder { .. }
            | Op::Sheet { .. }
            | Op::CloseSheet { .. } => self.ask_app(key, op),
        }
    }

    /// A change of clips goes to the library, a picture through where pictures are decoded.
    fn start_change(&mut self, key: Key, op: ClipOp) {
        match op {
            ClipOp::SetPicture { clip, picture } => {
                let (shared, librarian) =
                    (Arc::clone(&self.parts.shared), self.parts.librarian.clone());
                self.work(key, move |work| {
                    shared.pictures.set(work.addon(), clip, &picture)?;
                    librarian.touched(clip);
                    Ok(Blob::default())
                });
            }
            // The app deletes with its own question.
            ClipOp::Delete(_) => self.ask_app(key, Op::Clips(op)),
            op => {
                self.doing(&key, Doing::Work(Arc::default()));
                let (events, addon) = (self.parts.events.clone(), key.addon.clone());
                let done = move |result| {
                    let _ending = events.send(Event::Finished { key, result });
                };
                self.parts.librarian.change(&addon, op, done);
            }
        }
    }

    fn start_job(&mut self, key: &Key, op: Op) {
        match op {
            Op::Job { title } => {
                let id = self.next_number();
                let state = JobState { id, addon: key.addon.clone(), title, ..JobState::default() };
                self.jobs.insert(id, (key.clone(), state));
                self.doing(key, Doing::Job(id));
                self.is_told_jobs = false;
            }
            Op::JobProgress { job, part, text } => {
                let of = Key { ticket: job, ..key.clone() };
                if let Some(Opened { doing: Doing::Job(job), .. }) = self.open.get(&of)
                    && let Some((_, state)) = self.jobs.get_mut(job)
                {
                    state.part = part.or(state.part);
                    if !text.is_empty() || part.is_none() {
                        state.text = text;
                    }
                    self.is_told_jobs = false;
                }
                self.answer(key, Ok(Blob::default()));
            }
            _ => {}
        }
    }

    /// What is told of a running game goes to `step`, the rest is an order of its own.
    fn start_order(&mut self, key: &Key, op: RecorderOp, step: &mut Vec<RecorderOp>) {
        if matches!(
            op,
            RecorderOp::Now { .. } | RecorderOp::Moments(_) | RecorderOp::Bookmark { .. }
        ) {
            step.push(op);
            return self.answer(key, Ok(Blob::default()));
        }
        let Some(recorder) = self.newest(Who::Recorder) else {
            let text = t!("recorder.off");
            return self.answer(key, Err(fault(FaultKind::Unreachable, text)));
        };
        // It never passes what was said before it.
        self.step(&key.addon, step);
        let order = format!("{}-{}-{}", key.addon, key.run, key.ticket.0);
        let addon = key.addon.clone();
        self.orders.insert(order.clone(), key.clone());
        self.doing(key, Doing::Order(order.clone()));
        self.send(recorder, &FromHost::Order { order, addon, op });
    }

    /// Opens an operation.
    fn doing(&mut self, key: &Key, doing: Doing) {
        self.open.insert(key.clone(), Opened { doing, by: self.behind });
    }

    /// Does something on a thread of its own.
    fn work(&mut self, key: Key, job: impl FnOnce(&Work) -> Result<Blob, Fault> + Send + 'static) {
        let cancel = Arc::new(Cancel::default());
        self.doing(&key, Doing::Work(Arc::clone(&cancel)));
        self.begin(&self.lanes.quick, key, cancel, job);
    }

    /// Begins `op` in its line.
    fn make(&self, key: Key, cancel: Arc<Cancel>, op: MediaOp) {
        let media = Arc::clone(&self.parts.media);
        self.begin(self.lanes.of_media(&op), key, cancel, move |work| media.run(op, work));
    }

    fn begin(
        &self,
        lane: &Pool,
        key: Key,
        cancel: Arc<Cancel>,
        job: impl FnOnce(&Work) -> Result<Blob, Fault> + Send + 'static,
    ) {
        let library = self.parts.shared.library.clone();
        let work = Work::new(key.clone(), cancel, self.parts.events.clone(), library);
        let own = key.addon.clone();
        lane.run(&own, move || {
            let result = if work.is_cancelled() { Err(Fault::default()) } else { job(&work) };
            // Nobody wants it any more, or it begins again after the game.
            if !work.is_cancelled() {
                work.send(Event::Finished { key, result });
            }
        });
    }

    /// Whether a game runs; one that closed only has its last clips written.
    fn is_playing(&self) -> bool {
        self.games.iter().any(|run| run.ended == Time::default())
    }

    /// Whether the user waits for what an add-on says right now.
    fn is_waited_for(&self) -> bool {
        self.behind.is_some_and(|click| click.is_waited_for)
    }

    /// Makes a video nobody waits for, once no game runs.
    fn hold(&mut self, key: Key, op: MediaOp) {
        if self.is_playing() {
            return self.doing(&key, Doing::Held(op));
        }
        let cancel = Arc::new(Cancel::default());
        self.doing(&key, Doing::Media(Arc::clone(&cancel), op.clone()));
        self.make(key, cancel, op);
    }

    /// A game began: videos nobody waits for stop, and begin again after it; or it ended.
    fn hold_all(&mut self) {
        let is_held = self.is_playing();
        let mut goes_on = Vec::new();
        for (key, own) in &mut self.open {
            match &own.doing {
                Doing::Media(cancel, op) if is_held => {
                    cancel.set();
                    own.doing = Doing::Held(op.clone());
                }
                Doing::Held(op) if !is_held => goes_on.push((key.clone(), op.clone())),
                _ => {}
            }
        }
        for (key, op) in goes_on {
            self.hold(key, op);
        }
    }

    /// Whether the click behind an operation still has its opening, which is used up now.
    fn opens(&mut self, id: &str) -> bool {
        let click = self.behind.filter(|click| click.is_waited_for);
        let up = self.addons.get_mut(id).and_then(|own| own.up.as_mut());
        let (Some(up), Some(click)) = (up, click) else { return false };
        let before = up.openings.len();
        up.openings.retain(|own| *own != click.number);
        up.openings.len() < before
    }

    fn call(&mut self, key: Key, interface: String, method: String, args: Blob, shape: u64) {
        let Some(id) = self.provider(&interface) else {
            let text = format!("No add-on that is on provides `{interface}`");
            return self.answer(&key, Err(fault(FaultKind::Missing, text)));
        };
        self.ask_addon(Caller::Addon(key), &id, interface, method, args, shape);
    }

    /// The app does something for an add-on, in the window of the click behind it.
    fn ask_app(&mut self, key: Key, op: Op) {
        let Some(client) = self.window(self.behind) else {
            // Nobody is there to read a line; what needs an answer has none.
            let result = match op {
                Op::Tell { .. } | Op::CloseSheet { .. } => Ok(Blob::default()),
                _ => Err(fault(FaultKind::Unreachable, "Backspin's window is not open")),
            };
            return self.answer(&key, result);
        };
        let ask = self.next_number();
        let addon = key.addon.clone();
        self.doing(&key, Doing::Asked(ask));
        let is_question = matches!(op, Op::Confirm { .. });
        let asker = if is_question { Asker::Confirm(key) } else { Asker::Addon(key) };
        self.asks.insert(ask, Ask { asker, client });
        self.send(client, &FromHost::Ask { ask, addon, op });
    }

    /// Asks the user once whether clips may go to a place (`http`, Where clips go).
    fn ask_to_send(
        &mut self,
        key: Key,
        clips: Vec<ClipId>,
        bytes: u64,
        to: String,
        answer: Sender<Result<Blob, Fault>>,
    ) {
        let Some(client) = self.window_of(&key) else {
            let text = "Backspin's window is not open to ask whether the clip may be sent";
            let _gone = answer.send(Err(fault(FaultKind::Unreachable, text)));
            return;
        };
        let (ask, addon) = (self.next_number(), key.addon.clone());
        self.asks.insert(ask, Ask { asker: Asker::Work(key, answer), client });
        self.ask_whether(client, ask, &addon, (clips, bytes), to);
    }

    /// The question itself: may these clips of so many bytes go to `to`?
    fn ask_whether(
        &self,
        client: ClientId,
        ask: u64,
        id: &str,
        (clips, bytes): (Vec<ClipId>, u64),
        to: String,
    ) {
        let knows_user = self.addons.get(id).is_some_and(|own| own.keep.knows_user());
        let addon = id.to_owned();
        self.send(client, &FromHost::AskToSend { ask, addon, clips, bytes, to, knows_user });
    }

    /// Has the app do something for work that goes on after it.
    fn ask_for_work(&mut self, key: Key, op: Op, answer: Sender<Result<Blob, Fault>>) {
        let Some(client) = self.window_of(&key) else {
            let text = "Backspin's window is not open";
            let _gone = answer.send(Err(fault(FaultKind::Unreachable, text)));
            return;
        };
        let (ask, addon) = (self.next_number(), key.addon.clone());
        self.asks.insert(ask, Ask { asker: Asker::Work(key, answer), client });
        self.send(client, &FromHost::Ask { ask, addon, op });
    }

    fn answered(&mut self, client: ClientId, ask: u64, result: Result<Blob, Fault>) {
        if self.asks.get(&ask).is_none_or(|own| own.client != client) {
            return;
        }
        match self.asks.remove(&ask).map(|ask| ask.asker) {
            Some(Asker::Addon(key)) => self.finish(&key, result),
            // A no is a fault, so an add-on that waits for the yes stops there by itself.
            Some(Asker::Confirm(key)) => {
                let is_yes = |blob: Blob| match decode::<bool>(&blob.0) {
                    Ok(false) => Err(fault(FaultKind::Declined, "The user said no")),
                    _ => Ok(blob),
                };
                self.finish(&key, result.and_then(is_yes));
            }
            Some(Asker::Work(_, answer)) => {
                let _gone = answer.send(result);
            }
            Some(Asker::Place(id)) => self.may_store(&id, result.is_ok()),
            None => {}
        }
    }

    // The end of operations.

    /// Answers an operation that was never open.
    fn answer(&self, key: &Key, result: Result<Blob, Fault>) {
        self.mail(key, ToAddon::Done { ticket: key.ticket, result });
    }

    fn mail(&self, key: &Key, message: ToAddon) {
        let up = self.addons.get(&key.addon).and_then(|own| own.up.as_ref());
        if let Some(up) = up.filter(|up| up.run == key.run) {
            up.mail.send(Letter::Message(message));
        }
    }

    /// An open operation ended; one nobody waits for any more is nothing.
    fn finish(&mut self, key: &Key, result: Result<Blob, Fault>) {
        let Some(Opened { doing, .. }) = self.open.remove(key) else { return };
        if let Err(fault) = &result {
            tracing::info!("{}: an operation did not work: {fault}", key.addon);
        }
        match doing {
            Doing::Job(job) => {
                self.jobs.remove(&job);
                self.is_told_jobs = false;
            }
            Doing::Order(order) => drop(self.orders.remove(&order)),
            _ => {}
        }
        self.answer(key, result);
    }

    /// Nobody wants an operation any more.
    fn cancel(&mut self, key: &Key) {
        // Work that asked the user takes its question along.
        let of_work = self.asks.iter().find_map(|(ask, own)| match &own.asker {
            Asker::Work(own, _) if own == key => Some(*ask),
            _ => None,
        });
        if let Some(ask) = of_work {
            self.close_ask(ask);
        }
        match self.open.remove(key).map(|own| own.doing) {
            Some(Doing::Work(cancel) | Doing::Media(cancel, _)) => cancel.set(),
            Some(Doing::Asked(ask)) => self.close_ask(ask),
            Some(Doing::Job(job)) => {
                self.jobs.remove(&job);
                self.is_told_jobs = false;
            }
            Some(Doing::Call(call)) => {
                self.calls.remove(&call);
            }
            Some(Doing::Order(order)) => {
                self.orders.remove(&order);
                self.to_recorder(&FromHost::Release(order));
            }
            Some(Doing::Sleep(due)) => self.times.cancel(due),
            Some(Doing::Held(_)) | None => {}
        }
    }

    fn close_ask(&mut self, ask: u64) {
        if let Some(own) = self.asks.remove(&ask) {
            self.send(own.client, &FromHost::CancelAsk(ask));
        }
    }

    /// The user stops a job: its ticket ends, and the add-on ends the work that holds it.
    fn cancel_job(&mut self, job: u64) {
        if let Some((key, _)) = self.jobs.get(&job).cloned() {
            self.finish(&key, Err(fault(FaultKind::Declined, "The user stopped it")));
        }
    }

    // What changed outside.

    fn clips_changed(&mut self, changed: ClipsChanged) {
        let ClipsChanged { clips, is_ours, saved } = changed;
        if is_ours {
            self.everyone(&FromHost::ClipsChanged(clips.clone()));
        }
        // A view about one of them is asked again with the clips as they are now.
        let library = self.parts.shared.library.clips();
        let ids: HashSet<&ClipId> = clips.iter().collect();
        let has = |own: &[ClipId]| ids.is_empty() || own.iter().any(|id| ids.contains(id));
        let is_about = |about: &About| match about {
            About::Clip(id) | About::Frames { clip: id, .. } => has(&[*id]),
            About::Clips(ids) | About::Wall { clips: ids, .. } => has(ids),
            About::Library(game) => {
                clips.is_empty()
                    || clips
                        .iter()
                        .any(|id| library.get(*id).is_none_or(|held| held.clip.game == *game))
            }
            About::None | About::Whether | About::Game(_) | About::Shown(_) | About::Own(_) => {
                false
            }
        };
        for (view, open) in self.views.iter().filter(|(_, open)| is_about(&open.about)) {
            // One that does not run is asked when it starts.
            if let Some(up) = self.addons.get(&open.addon).and_then(|own| own.up.as_ref()) {
                up.mail.send(show(*view, open, true));
            }
        }
        for up in self.addons.values().filter_map(|own| own.up.as_ref()) {
            if up.has_clips.load(Ordering::SeqCst) {
                up.mail.send(Letter::Message(ToAddon::Changed(Changed::Clips(clips.clone()))));
            }
        }
        if let Some(id) = saved {
            self.publish(topic::CLIP_SAVED, &Blob(encode(&id)));
        }
    }

    /// A run is over when it leaves the list; what the recorder tells of one that goes on changes
    /// nothing but who is in front. Its end is told once the library has the clips it was told of
    /// before.
    fn games_changed(&mut self, runs: Vec<GameRun>) {
        let is_in = |runs: &[GameRun], own: &GameRun| runs.iter().any(|run| run.id == own.id);
        let before = std::mem::replace(&mut self.games, runs);
        if before == self.games {
            return;
        }
        let shared = &self.parts.shared.running;
        shared.write().unwrap_or_else(PoisonError::into_inner).clone_from(&self.games);
        for mut run in before.iter().filter(|run| !is_in(&self.games, run)).cloned() {
            if run.ended == Time::default() {
                run.ended = crate::runner::now();
            }
            self.ending.push(run.clone());
            let events = self.parts.events.clone();
            self.parts.librarian.after(move || {
                let _ending = events.send(Event::Over(run));
            });
        }
        let new = self.games.iter().filter(|run| !is_in(&before, run));
        let started: Vec<GameRun> = new.cloned().collect();
        for run in started {
            self.publish(topic::GAME_STARTED, &Blob(encode(&run)));
        }
        self.hold_all();
        self.everybody_hears(&ToAddon::Changed(Changed::Running));
    }

    /// The clips of a run are in the library.
    fn over(&mut self, run: &GameRun) {
        self.publish(topic::GAME_ENDED, &Blob(encode(run)));
        self.ending.retain(|own| own.id != run.id);
    }

    // How things stand.

    fn tell(&mut self) {
        if !std::mem::replace(&mut self.is_told_addons, true) {
            self.everyone(&FromHost::Addons(self.states()));
        }
        if !std::mem::replace(&mut self.is_told_jobs, true) {
            self.everyone(&FromHost::Jobs(self.job_list()));
        }
    }

    fn job_list(&self) -> Vec<JobState> {
        self.jobs.values().map(|(_, state)| state.clone()).collect()
    }

    fn states(&self) -> Vec<AddonState> {
        let language = &self.parts.shared.language;
        let language = language.read().unwrap_or_else(PoisonError::into_inner).clone();
        let state = |own: &Own| AddonState {
            package: own.package.in_language(&language),
            folder: own.found.folder.display().to_string(),
            is_on: own.choice.is_on(&own.found),
            condition: self.condition(own),
            refused: own.choice.refused.clone(),
            settings: own.keep.settings(None).unwrap_or_default(),
            games: own.keep.games(),
            secrets: own.keep.secrets_set(),
            entered: own.keep.entered(),
            memory: own.usage.memory.load(Ordering::Relaxed),
            cpu_ms: own.usage.cpu_ms.load(Ordering::Relaxed),
            is_ours: own.found.is_ours,
            storage: self.stores_as(&own.package.id),
        };
        let mut states: Vec<AddonState> = self.addons.values().map(state).collect();
        states.sort_by_key(|state| state.package.name.to_lowercase());
        states
    }

    /// Its condition, or what it lacks: an interface no add-on that is on provides.
    fn condition(&self, own: &Own) -> Condition {
        let is_there = |interface: &String| self.provider(interface).is_some();
        let lacks = own.package.setup.needs.iter().find(|interface| !is_there(interface));
        match lacks {
            Some(interface) if own.choice.is_on(&own.found) && own.found.problem.is_none() => {
                Condition::Cannot(format!("It needs an add-on that provides `{interface}`"))
            }
            _ => own.condition.clone(),
        }
    }
}

/// The id in a game's description (`Setup::games`).
fn game_id(game: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Game {
        id: String,
    }
    serde_json::from_str::<Game>(game).ok().map(|game| game.id)
}

fn show(view: ViewId, open: &Open, is_again: bool) -> Letter {
    let (contribution, about) = (open.contribution.clone(), open.about.clone());
    Letter::Show { view, contribution, about, is_again }
}

fn done(written: std::io::Result<()>) -> Result<Blob, Fault> {
    written.map(|()| Blob::default()).map_err(|error| keep::fault_of("It", &error))
}
