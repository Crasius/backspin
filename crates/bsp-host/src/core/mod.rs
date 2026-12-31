//! The host's state and the one thread that changes it ([`Core`]). Everything that happens is an
//! [`Event`] in one queue: a message of the app, something an add-on said, work that ended. So no
//! state needs a lock, and what comes first is done first.
//!
//! The state stands here; what is done with it, by topic, in the modules: [`packages`] and their
//! [`starts`], the [`clients`], the [`operations`] of add-ons with their [`interfaces`] and what
//! they ask the user ([`asks`]), the [`storage`] of those that keep clips elsewhere, who stands
//! where (`guests`), what they give to each other ([`points`]), and what changes [`outside`].

mod asks;
mod clients;
mod guests;
mod interfaces;
mod moving;
mod operations;
mod outside;
mod packages;
mod points;
#[cfg(test)]
mod stage;
mod starts;
mod storage;
mod times;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use backspin_contract::Blob;
use backspin_contract::clip::ClipId;
use backspin_contract::link::{AddonState, Agreed, Condition, FromHost, JobState, ToHost};
use backspin_contract::message::{Changed, FromAddon, GameRun, ToAddon, ViewId};
use backspin_contract::op::{Fault, Op};
use backspin_contract::package::{Package, Permission, Rests};
use bsp_ipc::{ClientId, FromClient};
use bsp_model::time::Timestamp;
use bsp_storage::carry::{Board, Carrier, Shown};
use bsp_storage::storage::Start;
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::packages::{Choice, Found};

use self::packages::swap::Ready;
use crate::Secrets;
use crate::install::Arrived;
use crate::keep::Keep;
use crate::library::{ClipsChanged, Librarian};
use crate::manners::{Behave, Stance};
use crate::net::http;
use crate::net::places::Places;
use crate::permission::Hosts;
use crate::points::Points;
use crate::runner::clicks::Click;
use crate::runner::code::Kept;
use crate::runner::mail::{Letter, Mail};
use crate::runner::{Life, Shared, Usage};
use crate::seams::MediaWork;
use crate::work::{Key, Lanes};

use asks::Ask;
use clients::{Open, Peer};
use interfaces::Call;
use operations::Opened;

pub(crate) use guests::Guests;
#[cfg(feature = "test-support")]
pub(crate) use guests::guests;
pub(crate) use outside::Telling;
pub use storage::Storages;
pub(crate) use storage::{STORAGE, Stored};
use times::{Due, Times};

/// Events done before the clients hear how things stand and the core looks at its times.
const TURN: usize = 256;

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
    /// What an add-on gives to a point (`points`).
    Gave {
        addon: String,
        run: u64,
        view: ViewId,
        content: Blob,
    },
    /// The engine `start` of a storage does something else now, or (not `is_up`) it ended.
    Stored {
        addon: String,
        start: Start,
        is_up: bool,
    },
    /// The storage of a removed add-on ended.
    StorageGone(String),
    /// The move of clips stands like this now (`moving`).
    Moves(Option<Box<Shown>>),
    /// The library's thread speaks the language the user reads now.
    Spoken,
    /// A storage needs an address its add-on signs.
    Sign {
        addon: String,
        method: String,
        args: Blob,
        answer: SyncSender<Result<Blob, Fault>>,
    },
    /// A storage needs what add-ons draw over a clip, in this file.
    Draw {
        clip: ClipId,
        file: PathBuf,
        answer: SyncSender<Result<Blob, Fault>>,
    },
    /// It waits for that file no longer.
    DrawNoMore(PathBuf),
    /// The user let the add-on send clips there (`http`, Where clips go).
    Destination {
        addon: String,
        place: String,
    },
    Clips(ClipsChanged),
    /// The package at this path, which the client asked for, is ready to take its place, or why it
    /// cannot.
    Arrived {
        client: ClientId,
        path: String,
        agreed: Option<Agreed>,
        result: Result<Box<Arrived>, String>,
    },
    /// An add-on is done with the turn it was in, and takes no more letters until it is told to
    /// (`packages::swap`).
    Held {
        addon: String,
        run: u64,
    },
    /// A turn of an add-on is over in which it heard of a clip of the recorder.
    Heard {
        addon: String,
        run: u64,
        letter: Letter,
    },
    /// Everybody who listens was told of this clip of the recorder ([`Telling`]).
    Told(ClipId),
    /// A run of a game is over, and its clips are in the library.
    Over(GameRun),
    /// A test moved the clock (`crate::world`).
    Stepped,
    /// The host shall end.
    Stop,
}

/// An add-on as the host has it.
struct Own {
    found: Found,
    package: Arc<Package>,
    /// Its code, once a start loaded it, while it is on.
    code: Arc<Kept>,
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
    /// What it lacks of the others it needs, while it is on ([`Core::needs_changed`]).
    rests: Option<Rests>,
    /// When it ended by itself.
    faults: VecDeque<Timestamp>,
}

impl Own {
    /// Whether the user wants it and it can be used here.
    fn is_on(&self) -> bool {
        self.choice.is_on(&self.found) && self.found.problem.is_none()
    }

    /// Whether nothing it needs is missing either.
    fn works(&self) -> bool {
        self.is_on() && self.rests.is_none()
    }

    /// What the user took back is refused from here on, whatever the add-on is doing.
    fn refuses_now(&self) {
        let mut gate = self.refused.write().unwrap_or_else(PoisonError::into_inner);
        gate.clone_from(&self.choice.refused);
    }

    /// What its requests go by; `is_waited_for` as in [`Core::is_waited_for`].
    fn for_requests(&self, is_waited_for: bool) -> http::Own {
        http::Own {
            keep: Arc::clone(&self.keep),
            hosts: Hosts::of(&self.package, &self.choice.refused),
            places: Arc::clone(&self.places),
            is_waited_for,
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
    /// The user did something in it, which its `State` may hold ([`Core::runs_on`]).
    is_used: bool,
    /// Its thread takes no more letters for now ([`Event::Held`]).
    is_held: bool,
    /// When it rests, if nothing comes until then ([`Core::rest_later`]).
    rests: Option<Due>,
}

/// What the windows have still to hear of the add-ons ([`Core::tell`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Untold {
    Nothing,
    /// How one or some of them stand.
    Stand,
    /// Which there are.
    Packages,
}

#[derive(Debug)]
enum Then {
    Wake(Key),
    /// Lets a start of an add-on rest that was done with every letter up to `until`.
    Rest {
        addon: String,
        run: u64,
        until: u64,
    },
    /// Lets go of the list of all clips ([`Core::let_clips_rest_later`]).
    RestClips,
    /// Ends the host if nobody came back since.
    Leave,
}

/// What the core is made of.
pub(crate) struct Parts {
    pub(crate) paths: AppPaths,
    pub(crate) catalogue: Arc<Catalogue>,
    pub(crate) programs: PathBuf,
    pub(crate) shared: Arc<Shared>,
    pub(crate) librarian: Librarian,
    pub(crate) events: Sender<Event>,
    pub(crate) secrets: Secrets,
    pub(crate) media: Arc<dyn MediaWork>,
    pub(crate) storages: Option<Storages>,
    pub(crate) behave: Behave,
    /// Has the recorder read the packages again ([`Core::tell_recorder`]).
    pub(crate) rereads: Box<dyn Fn() + Send>,
    /// How long an add-on that is done waits for more before it rests.
    pub(crate) rests_after: Duration,
    /// Whether the host stays although nobody is there.
    pub(crate) stays: bool,
}

pub(crate) struct Core {
    parts: Parts,
    lanes: Lanes,
    addons: BTreeMap<String, Own>,
    /// The order the user put them in (`bsp_store::packages::in_order`).
    order: Vec<String>,
    clients: HashMap<ClientId, Peer>,
    /// By the host's own number.
    views: HashMap<ViewId, Open>,
    /// The host's number of a client's view.
    view_of: HashMap<(ClientId, ViewId), ViewId>,
    open: HashMap<Key, Opened>,
    asks: HashMap<u64, Ask>,
    jobs: BTreeMap<u64, (Key, JobState)>,
    calls: HashMap<u64, Call>,
    points: Points<Key>,
    /// What the recorder does right now, by the orders' names.
    orders: HashMap<String, Key>,
    /// The storages of add-ons, by the add-on.
    storages: HashMap<String, storage::Kept>,
    /// Where a move of clips between two storages finds them, and the move (`moving`).
    board: Arc<Board>,
    carrier: Option<Carrier>,
    /// The storages of removed add-ons that have not ended yet.
    going: HashSet<String>,
    /// The storages that were looked at for what a program before them knew.
    taken: BTreeSet<String>,
    /// The sign-in each add-on waits for.
    signing: HashMap<String, Key>,
    /// The host ends: a storage gets no more addresses.
    is_ending: Arc<AtomicBool>,
    times: Times<Then>,
    /// When the host ends, while nobody is there.
    leaves: Option<Due>,
    /// When the list of all clips goes, while it is held and nobody needs it.
    clips_rest: Option<Due>,
    /// Every game that runs, the one in front first.
    games: Vec<GameRun>,
    /// How the program behaves since the last change ([`Core::behave`]).
    stance: Stance,
    /// Runs that are over, until their last clips are in the library.
    ending: Vec<GameRun>,
    /// The clips the recorder named last ([`Core::saved`]).
    saved: VecDeque<outside::Saved>,
    /// The click behind what an add-on says, while it is read ([`Core::said`]).
    behind: Option<Click>,
    /// Starts that were closed and whose threads have not ended yet.
    leaving: HashSet<(String, u64)>,
    /// The folders of removed add-ons, until nothing of them runs ([`Core::clear_away`]).
    removed: HashMap<String, PathBuf>,
    /// The packages that wait until the add-on in their place is done (`packages::swap`).
    ready: Vec<Ready>,
    /// The recorder reads the packages that count, or a window has it do so ([`Core::tell_recorder`]).
    is_recorder_told: bool,
    /// The last number given: a start, a view, a question, a job, a call.
    number: u64,
    /// How the windows heard that each add-on stands, without its package ([`Core::tell`]).
    told: BTreeMap<String, AddonState>,
    untold: Untold,
    is_told_jobs: bool,
    is_over: bool,
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the core's own; the others stand by topic beside it"
)]
impl Core {
    pub(crate) fn new(parts: Parts) -> Self {
        Self {
            lanes: Lanes::new(&parts.shared.alive),
            parts,
            addons: BTreeMap::new(),
            order: Vec::new(),
            clients: HashMap::new(),
            views: HashMap::new(),
            view_of: HashMap::new(),
            open: HashMap::new(),
            asks: HashMap::new(),
            jobs: BTreeMap::new(),
            calls: HashMap::new(),
            points: Points::default(),
            orders: HashMap::new(),
            storages: HashMap::new(),
            going: HashSet::new(),
            taken: BTreeSet::new(),
            signing: HashMap::new(),
            is_ending: Arc::default(),
            board: Arc::default(),
            carrier: None,
            times: Times::default(),
            leaves: None,
            clips_rest: None,
            games: Vec::new(),
            stance: Stance::Unseen,
            ending: Vec::new(),
            saved: VecDeque::new(),
            behind: None,
            leaving: HashSet::new(),
            removed: HashMap::new(),
            ready: Vec::new(),
            is_recorder_told: true,
            number: 0,
            told: BTreeMap::new(),
            untold: Untold::Nothing,
            is_told_jobs: true,
            is_over: false,
        }
    }

    /// Runs until the host shall end.
    pub(crate) fn run(mut self, events: &Receiver<Event>) {
        self.find_addons();
        self.start_background();
        self.carry();
        self.leave_later();
        while !self.is_over {
            let Some(event) = self.next(events) else { continue };
            self.take(event);
            // What waits already is done before anybody is told how things stand.
            for event in events.try_iter().take(TURN) {
                self.take(event);
            }
            self.swap();
            self.tell();
            self.tell_recorder();
            self.let_clips_rest_later();
        }
        self.end(events);
    }

    /// Ends every add-on and every storage; `events` is what may still wait for an answer.
    fn end(&mut self, events: &Receiver<Event>) {
        self.end_calls();
        let ids: Vec<String> = self.addons.keys().cloned().collect();
        for id in ids {
            self.close(&id);
        }
        self.end_storages(events);
        // Whatever still runs ends with this program.
        for folder in std::mem::take(&mut self.removed).into_values() {
            bsp_store::packages::sweep_package(&folder);
        }
    }

    /// The next event; `None` when a time came first, whose work is done then.
    fn next(&mut self, events: &Receiver<Event>) -> Option<Event> {
        self.parts.shared.world.sleeps_for(|| self.times.all());
        let Some(left) = self.times.wait(self.now()) else { return events.recv().ok() };
        if !left.is_zero() {
            match self.parts.shared.world.wait(events, left) {
                Ok(event) => return Some(event),
                Err(RecvTimeoutError::Disconnected) => return Some(Event::Stop),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        self.do_due();
        None
    }

    fn now(&self) -> Timestamp {
        self.parts.shared.world.now()
    }

    /// Does what is due by now.
    fn do_due(&mut self) {
        while let Some(then) = self.times.take(self.now()) {
            match then {
                Then::Wake(key) => self.finish(&key, Ok(Blob::default())),
                Then::Rest { addon, run, until } => self.rest(&addon, run, until),
                Then::RestClips => {
                    self.clips_rest = None;
                    self.let_clips_rest();
                }
                Then::Leave => self.leave(),
            }
        }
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
                    self.untold = self.untold.max(Untold::Stand);
                }
            }
            Event::Said { addon, run, by, said } => self.said(&addon, run, by, said),
            Event::Quiet { addon, run, until } => self.rest_later(&addon, run, until),
            Event::Ended { addon, run, why } => {
                let start = (addon, run);
                if self.leaving.remove(&start) {
                    self.clear_away(&start.0);
                } else {
                    self.ended(&start.0, run, why, true);
                }
                self.let_clips_rest();
            }
            Event::Finished { key, result } => self.finish(&key, result),
            Event::Progress { key, data } => {
                if self.open.contains_key(&key) {
                    self.mail(&key, ToAddon::Progress { ticket: key.ticket, data });
                }
            }
            Event::PictureKept { addon, name } => {
                self.windows_hear(&FromHost::PictureKept { addon, name });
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
            Event::Gave { addon, run, view, content } => {
                if self.current(&addon, run).is_some() {
                    self.gave(view, &content);
                }
            }
            Event::Stored { addon, start, is_up } => self.stored(&addon, start, is_up),
            Event::StorageGone(addon) => self.storage_gone(&addon),
            Event::Moves(shown) => self.moves(shown.map(|shown| *shown)),
            Event::Spoken => self.move_speaks(),
            Event::Sign { addon, method, args, answer } => {
                self.sign(&addon, method, args, answer);
            }
            Event::Draw { clip, file, answer } => self.draw(clip, file, answer),
            Event::DrawNoMore(file) => self.draw_no_more(&file),
            Event::Destination { addon, place } => {
                if let Some(own) = self.addons.get_mut(&addon) {
                    own.choice.destinations.insert(place);
                    self.save_choices();
                }
            }
            Event::Clips(changed) => self.clips_changed(changed),
            Event::Arrived { client, path, agreed, result } => {
                self.arrived((client, path), agreed, result);
            }
            Event::Held { addon, run } => self.held(&addon, run),
            Event::Heard { addon, run, letter } => self.heard_of(&addon, run, letter),
            Event::Told(clip) => self.told_of(clip),
            Event::Over(run) => self.over(&run),
            Event::Stepped => self.do_due(),
            Event::Stop => self.is_over = true,
        }
    }
}
