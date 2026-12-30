//! The recorder's line to the add-on host ([`HostLink`]): the games' code runs there, and what
//! add-ons say and want comes back over it (`backspin_contract::link`, The recorder).
//!
//! - **Asking a game's code** ([`HostLink::code`]). The threads that hear a game stay in this
//!   process, so nothing the game says is lost while the host starts or after it died. A thread
//!   that has something asks and waits for the answer. The answer comes with what the add-on said
//!   in that step, which goes to the engine first; the answer names the step
//!   (`bsp_integration::Said::step`), so its events and those facts stay together.
//! - **A question outlives the host.** The code holds nothing between two questions
//!   (`bsp_integration::Memory`), so one that was under way when the host or its add-on ended is
//!   asked again as it was, in the order of all that are open, by the next host or the add-on's next
//!   start. One that had [`MOST_TRIES`] of them end on it hears [`GameAnswer::Gone`], as does one
//!   that waited [`PATIENCE`], that whoever asked no longer waits for ([`GameCode::stop`]), or that
//!   no add-on that is on can answer. Bound: every source has one question open.
//! - **One thread** (`bsp-host-link`) finds the host, starts it when none answers and sends;
//!   nobody else waits for it but the threads that asked.
//! - **When there is a host.** Only where an add-on has something to do ([`Needs`],
//!   [`Keeper::is_wanted`]): beside a game whose add-on has code, until [`IDLE`] after the last
//!   such game ended, and for what somebody listens to. Beside any other game the recorder starts
//!   none. While an add-on works in the background the line is always there: that is how such an
//!   add-on runs from the sign-in on.
//! - **A host that runs already** hears of every game, whoever started it: videos nobody waits for
//!   wait for the game's end, and what an add-on wants recorded reaches the recorder. The app says
//!   when it has a host ([`HostLink::app_has_host`]), since Windows announces no pipe; then the
//!   line joins it while a game runs, and starts none.
//! - **A host that ends** takes along what its add-ons said ([`FromHost::Silent`] of all of them).
//!   While a line is wanted it is started again at once, unless it did not live [`LIVES`]: then
//!   the end of that pause tries again, and so on every [`LIVES`], while a line is wanted or a
//!   question is open.
//! - **A host on its way out** still answers for a moment: its pipe has a place for each of its
//!   clients, and they go one after the other. A line it took although nobody started it, and that
//!   ends soon, says nothing of the next host, so that is started at once and no question counts it
//!   as one that ended on it; [`MOST_LEAVING`] in a row at most.
//! - **What waits for a host.** A clip that was saved, the end of a game and an entry of the tray menu
//!   the user picked are said once, so they are kept for whoever listens while there is no line
//!   ([`Keeper::kept`]) and go out in their order when there is one. The first of them that comes
//!   sets a deadline for the end of that pause; nothing looks at a clock otherwise. When no host is
//!   there then either, they wait for the next thing to say. Bound (our own): [`MOST_KEPT`], the
//!   oldest goes first.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use backspin_contract::link::{Answered, FromHost, SPEAKS, ToHost, Who};
use backspin_contract::message::GameRun;
use backspin_contract::op::FaultKind;
use backspin_contract::{Blob, CONTRACT, decode, encode};
use bsp_games::Needs;
use bsp_integration::{Game, GameAnswer, GameAsk, GameCode};
use bsp_ipc::{ClientId, DisconnectReason, HostClient, HostEvent, IpcError};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use crate::tray::Balloon;
use crate::tray::added;

/// The longest a source waits for an answer (our own number): a host that starts anew needs a
/// second or two, one that died young [`LIVES`] more, and an add-on that hangs is ended long before.
const PATIENCE: Duration = Duration::from_secs(60);
/// How many hosts or starts of its add-on may end on one question (our own number).
const MOST_TRIES: u32 = 3;
/// How long the line stays once nobody needs it: the last clips of a game are written by then.
const IDLE: Duration = Duration::from_secs(60);
/// How long a host lives at least that is started again at once.
const LIVES: TimeSpan = TimeSpan::from_secs(20);
/// How many hosts on their way out one line may meet in a row (our own number): as many as a pipe has
/// places.
const MOST_LEAVING: u32 = 4;
/// What waits for a host at most: an evening's clips.
const MOST_KEPT: usize = 128;
/// Windows announces no pipe that opens, so the line looks again with a growing pause, about 10 s
/// in all.
const TRIES: u32 = 14;
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const MAX_PAUSE: Duration = Duration::from_secs(1);

/// Starts the host's program.
pub type StartHost = Box<dyn Fn() -> io::Result<()> + Send>;
/// Takes what add-ons say and want, and numbers it.
type Heard = Box<dyn Fn(FromHost) -> u64 + Send + Sync>;
/// Shows the user what an add-on says at the tray.
type Told = Box<dyn Fn(Balloon) + Send + Sync>;

/// The line (module doc); cheap to clone.
#[derive(Clone)]
pub struct HostLink(Arc<Line>);

struct Line {
    to: Sender<Do>,
    /// Who waits for the answer to which question.
    waiting: Mutex<HashMap<u64, Sender<GameAnswer>>>,
    asked: AtomicU64,
    heard: Mutex<Option<Heard>>,
    told: Mutex<Option<Told>>,
}

enum Do {
    Say(Box<ToHost>),
    Needs(Needs),
    /// An app has a line to a host now, or it left.
    App(ClientId, bool),
    /// A question has its answer, or nobody waits for one any more.
    Settled(u64),
    /// The add-on ended on a question; why, for the log.
    Again(u64, String),
    /// The connection ended; why, for the log.
    Ended(String),
    Close,
    /// Looks at the deadline as its end does, for a clock that a test steps, and says when all
    /// before it is done: whether there is a line that goes unless something comes.
    #[cfg(test)]
    Look(Sender<bool>),
}

impl HostLink {
    /// The line to the host at the pipe `name`, which `start` starts; nothing starts yet.
    pub fn new(name: String, start: StartHost, clock: Arc<dyn Clock>) -> io::Result<Self> {
        let (to, does) = mpsc::channel();
        let line = Arc::new(Line {
            to,
            waiting: Mutex::default(),
            asked: AtomicU64::new(0),
            heard: Mutex::default(),
            told: Mutex::default(),
        });
        let keeper = Keeper {
            name,
            start,
            line: Arc::clone(&line),
            client: None,
            open: BTreeMap::new(),
            running: Vec::new(),
            needs: Needs::default(),
            apps: HashSet::new(),
            since: clock.now(),
            clock,
            was_there: false,
            leaving: 0,
            tried: None,
            does,
            later: VecDeque::new(),
            kept: VecDeque::new(),
            is_due: false,
        };
        thread::Builder::new().name("bsp-host-link".into()).spawn(move || keeper.run())?;
        Ok(Self(line))
    }

    /// What add-ons say goes to `heard` from now on, which gives the number of the newest message.
    pub fn listen(&self, heard: impl Fn(FromHost) -> u64 + Send + Sync + 'static) {
        *self.0.heard.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(heard));
    }

    /// What add-ons say to the user while no window is open goes to `told` from now on.
    pub fn tells(&self, told: impl Fn(Balloon) + Send + Sync + 'static) {
        *self.0.told.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(told));
    }

    /// What the add-ons that are on need.
    pub fn needs(&self, needs: Needs) {
        self.0.does(Do::Needs(needs));
    }

    /// The app has a line to a host: one more place to say which games run (module doc).
    pub fn app_has_host(&self, app: ClientId) {
        self.0.does(Do::App(app, true));
    }

    /// The app is gone.
    pub fn app_left(&self, app: ClientId) {
        self.0.does(Do::App(app, false));
    }

    /// Tells the host something; never waits.
    pub fn tell(&self, message: ToHost) {
        self.0.does(Do::Say(Box::new(message)));
    }

    /// The code of `game`, in its add-on.
    pub fn code(&self, game: &'static Game) -> Arc<dyn GameCode> {
        Arc::new(HostCode {
            line: Arc::clone(&self.0),
            game,
            is_stopped: AtomicBool::new(false),
            asking: Mutex::default(),
            gone: Mutex::default(),
        })
    }

    /// Ends the line; whoever waits for an answer hears that nobody is there.
    pub fn close(&self) {
        self.0.does(Do::Close);
    }
}

impl Line {
    fn does(&self, next: Do) {
        // The thread ends with the recorder.
        let _ended = self.to.send(next);
    }

    fn answer(&self, ask: u64, answer: GameAnswer) {
        self.does(Do::Settled(ask));
        let waits = self.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&ask);
        if let Some(waits) = waits {
            // It gave up waiting.
            let _gone = waits.send(answer);
        }
    }

    fn hear(&self, said: FromHost) -> Option<u64> {
        let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.as_ref().map(|heard| heard(said))
    }

    /// One message of the host, on the connection's thread.
    fn notice(&self, said: FromHost) {
        match said {
            FromHost::Step { addon, ops, answer } => {
                let step = self.hear(FromHost::Step { addon, ops, answer: None });
                let Some(Answered { ask, result }) = answer else { return };
                let mut answer = match result {
                    // Without the reader's own words: an answer may hold a credential.
                    Ok(answer) => decode(&answer.0).unwrap_or_else(|_| {
                        GameAnswer::Gone("the add-on's answer did not read".to_owned())
                    }),
                    Err(fault) if fault.kind == FaultKind::Lost => {
                        return self.does(Do::Again(ask, fault.text));
                    }
                    Err(fault) => GameAnswer::Gone(fault.text),
                };
                match &mut answer {
                    GameAnswer::Said(said, _) => said.step = step,
                    GameAnswer::Pushed(said, _) => {
                        said.iter_mut().flatten().for_each(|said| said.step = step);
                    }
                    _ => {}
                }
                self.answer(ask, answer);
            }
            FromHost::Order { .. } | FromHost::Release(_) | FromHost::Silent(_) => {
                self.hear(said);
            }
            FromHost::Say { from, text, is_warning } => {
                let told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(told) = told.as_ref() {
                    told(added::balloon(&from, &text, is_warning));
                }
            }
            _ => {}
        }
    }
}

/// A game's code on the other side of the line, for one source.
struct HostCode {
    line: Arc<Line>,
    game: &'static Game,
    is_stopped: AtomicBool,
    /// The questions under way.
    asking: Mutex<HashSet<u64>>,
    /// Why the last question had no answer, so the log says it once.
    gone: Mutex<Option<String>>,
}

impl HostCode {
    fn asking(&self) -> MutexGuard<'_, HashSet<u64>> {
        self.asking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answered(&self, ask: &GameAsk) -> GameAnswer {
        let number = self.line.asked.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = mpsc::channel();
        self.line.waiting.lock().unwrap_or_else(PoisonError::into_inner).insert(number, answer);
        self.asking().insert(number);
        if self.is_stopped.load(Ordering::SeqCst) {
            self.stop();
        } else {
            let (game, data) = (self.game.id.to_owned(), Blob(encode(ask)));
            self.line.does(Do::Say(Box::new(ToHost::Heard { ask: number, game, data })));
        }
        let answer = answered.recv_timeout(PATIENCE).unwrap_or_else(|_| {
            self.line.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&number);
            self.line.does(Do::Settled(number));
            GameAnswer::Gone("the add-on did not answer".to_owned())
        });
        self.asking().remove(&number);
        answer
    }
}

impl GameCode for HostCode {
    fn ask(&self, ask: GameAsk) -> GameAnswer {
        let answer = self.answered(&ask);
        let mut gone = self.gone.lock().unwrap_or_else(PoisonError::into_inner);
        match &answer {
            GameAnswer::Gone(why) if gone.as_ref() == Some(why) => {}
            GameAnswer::Gone(why) => {
                tracing::warn!("{}: {ask:?} has no answer: {why}", self.game.name);
                *gone = Some(why.clone());
            }
            _ => *gone = None,
        }
        answer
    }

    fn stop(&self) {
        self.is_stopped.store(true, Ordering::SeqCst);
        let asking: Vec<u64> = self.asking().iter().copied().collect();
        for ask in asking {
            self.line.answer(ask, GameAnswer::Gone("nobody waits for it".to_owned()));
        }
    }
}

/// A question without an answer yet (module doc, A question outlives the host).
struct Open {
    message: ToHost,
    /// How many hosts or starts of its add-on ended on it.
    ended: u32,
}

/// The thread's side.
struct Keeper {
    name: String,
    start: StartHost,
    line: Arc<Line>,
    client: Option<HostClient>,
    /// The questions without an answer, in the order they were asked.
    open: BTreeMap<u64, Open>,
    /// The games that run, as the engine said last.
    running: Vec<GameRun>,
    needs: Needs,
    /// The apps that said they have a line to a host. Bound: the places of the recorder's pipe.
    apps: HashSet<ClientId>,
    /// When the connection was made.
    since: Timestamp,
    /// Whether the host of the connection was there already, and nobody started it for this line.
    was_there: bool,
    /// How many of them in a row were on their way out (module doc).
    leaving: u32,
    /// When the host was last looked for in vain, or did not live long.
    tried: Option<Timestamp>,
    clock: Arc<dyn Clock>,
    does: Receiver<Do>,
    /// What came while the host was looked for.
    later: VecDeque<Do>,
    /// What waits for a host, after the games that ran before it (module doc).
    kept: VecDeque<ToHost>,
    /// The end of the pause is a deadline: a line is wanted, a question is open, or something was kept
    /// since the last try.
    is_due: bool,
}

impl Keeper {
    fn run(mut self) {
        loop {
            let next = match (self.later.pop_front(), self.deadline()) {
                (Some(next), _) => Ok(next),
                (None, Some(wait)) => self.does.recv_timeout(wait),
                (None, None) => self.does.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Do::Say(message)) => self.say(&message),
                Ok(Do::Needs(needs)) => self.needs(needs),
                Ok(Do::App(app, is_there)) => self.app(app, is_there),
                Ok(Do::Settled(ask)) => {
                    self.open.remove(&ask);
                }
                Ok(Do::Again(ask, why)) => self.again(ask, &why),
                Ok(Do::Ended(why)) => self.ended(&why),
                #[cfg(test)]
                Ok(Do::Look(done)) => {
                    if self.client.is_none() {
                        self.look();
                    }
                    let _over = done.send(self.client.is_some() && self.deadline().is_some());
                }
                Err(RecvTimeoutError::Timeout) if self.client.is_none() => self.look(),
                Err(RecvTimeoutError::Timeout) => self.client = None,
                Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => {
                    self.client = None;
                    self.nobody("the recorder ends");
                    return;
                }
            }
        }
    }

    /// How long to wait for the next thing to do: to the end of the pause while something waits for
    /// a host, for [`IDLE`] with a line nobody needs, and without end otherwise.
    fn deadline(&self) -> Option<Duration> {
        if self.client.is_some() {
            return (!self.is_of_use() && self.open.is_empty()).then_some(IDLE);
        }
        self.is_due.then(|| {
            let left = self.left().as_millis().max(0).cast_unsigned();
            // The part of a millisecond that was cut off.
            Duration::from_millis(left + 1)
        })
    }

    /// What is left of the pause after a host that was not there or did not live long.
    fn left(&self) -> TimeSpan {
        self.tried.map_or(TimeSpan::ZERO, |tried| LIVES - self.clock.now().since(tried))
    }

    /// Goes back to the host when the pause is over, for what is still wanted of it.
    fn look(&mut self) {
        if self.is_due && self.left() <= TimeSpan::ZERO {
            self.is_due = false;
            if self.is_missed() {
                self.back();
            }
        }
    }

    /// Whether anything waits for a host that is not there.
    fn is_missed(&self) -> bool {
        self.is_wanted() || !self.open.is_empty() || !self.kept.is_empty()
    }

    /// The line again, where there is none; without one the end of the pause tries again while it is
    /// wanted or a question is open.
    fn back(&mut self) {
        if let Err(why) = self.reach() {
            tracing::debug!("there is no line to the add-on host: {why}");
            self.is_due |= self.is_wanted() || !self.open.is_empty();
        }
    }

    /// Keeps `message` for the next line; `before` are the games that ran then.
    fn keep(&mut self, message: &ToHost, before: Vec<GameRun>) {
        let is_first_game = before.is_empty() && matches!(message, ToHost::Running(_));
        if self.kept.is_empty() && !is_first_game {
            self.kept.push_back(ToHost::Running(before));
        }
        self.kept.push_back(message.clone());
        if self.kept.len() > MOST_KEPT {
            tracing::warn!("no add-on host for long: the oldest of what it should hear is dropped");
            // The first says which games ran, for all that follows up to the next that does.
            if let Some(games @ ToHost::Running(_)) = self.kept.remove(1) {
                self.kept.pop_front();
                self.kept.push_front(games);
            }
        }
        self.is_due = true;
    }

    /// Whether there has to be a host without anything to say.
    fn is_wanted(&self) -> bool {
        self.needs.is_always() || self.running.iter().any(|run| self.needs.is_beside(&run.game))
    }

    /// Whether a host that runs has to hear what the recorder says (module doc, A host that runs
    /// already).
    fn is_of_use(&self) -> bool {
        let is_told = !self.apps.is_empty() && !self.running.is_empty();
        self.is_wanted() || (is_told && !self.needs.is_nothing())
    }

    fn needs(&mut self, needs: Needs) {
        self.needs = needs;
        if self.needs.is_nothing() {
            self.kept.clear();
            self.is_due = false;
            self.nobody("no add-on is on");
        } else {
            // One is on since this moment: its game runs already, or it works without one.
            self.follow();
        }
    }

    /// An app has a line to a host now, or it left. The end of [`IDLE`] lets go of one that was
    /// there for the app alone.
    fn app(&mut self, app: ClientId, is_there: bool) {
        if is_there {
            self.apps.insert(app);
            self.follow();
        } else {
            self.apps.remove(&app);
        }
    }

    /// Has the line that is needed now: a host for what is wanted, else the one that runs.
    fn follow(&mut self) {
        if self.is_wanted() {
            self.back();
        } else if self.client.is_none() && self.is_of_use() {
            self.join();
        }
    }

    /// Whether somebody has to hear `message` once, however long it takes (module doc, What waits
    /// for a host); `before` are the games that ran until then.
    fn is_awaited(&self, message: &ToHost, before: &[GameRun]) -> bool {
        match message {
            ToHost::Running(runs) => {
                self.needs.hears_games() && !(before.is_empty() && runs.is_empty())
            }
            ToHost::Saved(_) => self.needs.hears_clips(),
            ToHost::Run { .. } => !self.needs.is_nothing(),
            _ => false,
        }
    }

    fn say(&mut self, message: &ToHost) {
        if let ToHost::Heard { ask, .. } = message {
            return self.ask(*ask, message);
        }
        let before = match message {
            ToHost::Running(runs) => std::mem::replace(&mut self.running, runs.clone()),
            _ => self.running.clone(),
        };
        let is_awaited = self.is_awaited(message, &before);
        if let Some(client) = &self.client {
            let Err(error) = client.send(message) else { return };
            tracing::debug!("the add-on host was not told: {error}");
            if is_awaited {
                // It is about to be told that this one ended.
                self.keep(message, before);
            }
        } else if is_awaited {
            self.keep(message, before);
            self.back();
        } else if matches!(message, ToHost::Running(_)) {
            // Whoever is found hears which games run first.
            self.follow();
        }
    }

    /// Asks the host, or the next one when there is none (module doc, A question outlives the
    /// host).
    fn ask(&mut self, ask: u64, message: &ToHost) {
        if self.needs.is_nothing() {
            return self.line.answer(ask, GameAnswer::Gone("no add-on is on".to_owned()));
        }
        self.open.insert(ask, Open { message: message.clone(), ended: 0 });
        match &self.client {
            // One that fails is about to be told to have ended.
            Some(client) => drop(client.send(message)),
            None => self.back(),
        }
    }

    /// The add-on ended on the question `ask`.
    fn again(&mut self, ask: u64, why: &str) {
        self.ended_on(ask, why);
        if let (Some(open), Some(client)) = (self.open.get(&ask), &self.client) {
            drop(client.send(&open.message));
        }
    }

    /// Counts an end on the question `ask`, which has its answer once there were too many.
    fn ended_on(&mut self, ask: u64, why: &str) {
        let Some(open) = self.open.get_mut(&ask) else { return };
        open.ended += 1;
        if open.ended >= MOST_TRIES {
            self.open.remove(&ask);
            self.line.answer(ask, GameAnswer::Gone(why.to_owned()));
        }
    }

    /// The connection, made if there is none and one is needed.
    fn reach(&mut self) -> Result<&HostClient, String> {
        if self.client.is_none() {
            if self.needs.is_nothing() {
                return Err("no add-on is on".to_owned());
            }
            if self.left() > TimeSpan::ZERO {
                return Err("the add-on host does not run".to_owned());
            }
            match self.find(true) {
                Ok(client) => self.has(client),
                Err(error) => {
                    self.tried = Some(self.clock.now());
                    tracing::warn!("the add-on host was not reached: {error}");
                    return Err(error.to_string());
                }
            }
        }
        self.client.as_ref().ok_or_else(|| "the add-on host does not run".to_owned())
    }

    fn has(&mut self, client: HostClient) {
        (self.tried, self.since) = (None, self.clock.now());
        self.client = Some(client);
    }

    /// The line to a host that runs; without one there is nobody to tell.
    fn join(&mut self) {
        match self.find(false) {
            Ok(client) => self.has(client),
            Err(error) => tracing::debug!("no add-on host runs: {error}"),
        }
    }

    /// Finds the host and says who is there; when none answers, it is started if it `may_start`.
    fn find(&mut self, may_start: bool) -> Result<HostClient, IpcError> {
        let mut tries = 0;
        self.was_there = true;
        let client = loop {
            match self.connect() {
                Ok(client) => break client,
                Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    if self.was_there {
                        if !may_start {
                            return Err(error.into());
                        }
                        self.was_there = false;
                        (self.start)()?;
                    } else if tries >= TRIES {
                        return Err(error.into());
                    }
                }
                // It is on its way out, or every place is taken for a moment.
                Err(IpcError::Busy) if tries < TRIES => {}
                Err(error) => return Err(error),
            }
            self.pause(FIRST_PAUSE.saturating_mul(1 << tries.min(8)).min(MAX_PAUSE))?;
            tries += 1;
        };
        client.send(&ToHost::Hello { who: Who::Recorder, contract: CONTRACT, speaks: SPEAKS })?;
        if !self.kept.iter().any(|own| matches!(own, ToHost::Running(_))) {
            client.send(&ToHost::Running(self.running.clone()))?;
        }
        while let Some(message) = self.kept.front() {
            client.send(message)?;
            self.kept.pop_front();
        }
        for open in self.open.values() {
            client.send(&open.message)?;
        }
        self.is_due = false;
        tracing::info!("the add-on host is there");
        Ok(client)
    }

    /// Waits; what comes meanwhile is done later. Fails when the recorder ends.
    fn pause(&mut self, pause: Duration) -> io::Result<()> {
        let began = self.clock.now();
        loop {
            let waited = u64::try_from(self.clock.now().since(began).as_millis()).unwrap_or(0);
            match self.does.recv_timeout(pause.saturating_sub(Duration::from_millis(waited))) {
                Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => {
                    self.later.push_front(Do::Close);
                    return Err(io::Error::other("the recorder ends"));
                }
                Ok(next) => self.later.push_back(next),
                Err(RecvTimeoutError::Timeout) => return Ok(()),
            }
        }
    }

    fn connect(&self) -> Result<HostClient, IpcError> {
        let line = Arc::clone(&self.line);
        HostClient::connect(&self.name, move |event| match event {
            HostEvent::Notice(said) => line.notice(said),
            HostEvent::Disconnected(DisconnectReason::Stopped) => {}
            HostEvent::Disconnected(why) => line.does(Do::Ended(format!("{why:?}"))),
        })
    }

    fn ended(&mut self, why: &str) {
        tracing::warn!("the add-on host ended: {why}");
        self.client = None;
        let now = self.clock.now();
        let is_young = now.since(self.since) < LIVES;
        let was_leaving = is_young && self.was_there && self.leaving < MOST_LEAVING;
        if was_leaving {
            self.leaving += 1;
        } else {
            self.leaving = 0;
            for ask in self.open.keys().copied().collect::<Vec<_>>() {
                self.ended_on(ask, "the add-on host ended");
            }
        }
        self.line.hear(FromHost::Silent(String::new()));
        self.tried = (is_young && !was_leaving).then_some(now);
        if self.is_missed() {
            self.back();
        }
    }

    /// Whoever waits for an answer hears that there is none.
    fn nobody(&mut self, why: &str) {
        for ask in std::mem::take(&mut self.open).into_keys() {
            self.line.answer(ask, GameAnswer::Gone(why.to_owned()));
        }
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
