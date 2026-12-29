//! The recorder's line to the add-on host ([`HostLink`]): the games' code runs there, and what
//! add-ons say and want comes back over it (`backspin_contract::link`, The recorder).
//!
//! - **Asking a game's code** ([`HostLink::code`]). The threads that hear a game stay in this
//!   process, so nothing the game says is lost while the host starts or after it died. A thread
//!   that has something asks and waits for the answer. The answer comes with what the add-on said
//!   in that step, which goes to the engine first; the answer names the step
//!   (`bsp_integration::Said::step`), so its events and those facts stay together. Without an
//!   answer it hears [`GameAnswer::Gone`]: the source starts over with a baseline.
//! - **One thread** (`bsp-host-link`) finds the host, starts it when none answers and sends;
//!   nobody else waits for it but the threads that asked.
//! - **When there is a line.** Only while an add-on with code is on ([`HostLink::needs`]): from the
//!   first thing there is to say, which is that a game runs, until [`IDLE`] after the last game
//!   ended. So a recorder that waits for a game holds no host up. While an add-on works in the
//!   background the line is always there: that is how such an add-on runs from the sign-in on.
//! - **A host that ends** takes along what its add-ons said ([`FromHost::Silent`] of all of them).
//!   While a line is wanted it is started again at once, unless it did not live [`LIVES`]: then
//!   the next thing to say tries again, at most every [`LIVES`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use backspin_contract::link::{Answered, FromHost, ToHost, Who};
use backspin_contract::message::GameRun;
use backspin_contract::{Blob, CONTRACT, decode, encode};
use bsp_integration::{Game, GameAnswer, GameAsk, GameCode};
use bsp_ipc::{DisconnectReason, HostClient, HostEvent, IpcError};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

/// The longest a source waits for an answer (our own number): a host that starts anew needs a
/// second or two, an add-on that hangs is ended long before.
const ANSWER_WAIT: Duration = Duration::from_secs(20);
/// How long the line stays after the last game ended: its last clips are written by then.
const IDLE: Duration = Duration::from_secs(60);
/// How long a host lives at least that is started again at once.
const LIVES: TimeSpan = TimeSpan::from_secs(20);
/// Windows announces no pipe that opens, so the line looks again with a growing pause, about 10 s
/// in all.
const TRIES: u32 = 14;
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const MAX_PAUSE: Duration = Duration::from_secs(1);

/// Starts the host's program.
pub type StartHost = Box<dyn Fn() -> io::Result<()> + Send>;
/// Takes what add-ons say and want, and numbers it.
type Heard = Box<dyn Fn(FromHost) -> u64 + Send + Sync>;

/// The line (module doc); cheap to clone.
#[derive(Clone)]
pub struct HostLink(Arc<Line>);

struct Line {
    to: Sender<Do>,
    /// Who waits for the answer to which question.
    waiting: Mutex<HashMap<u64, Sender<GameAnswer>>>,
    asked: AtomicU64,
    heard: Mutex<Option<Heard>>,
}

enum Do {
    Say(Box<ToHost>),
    Needs(Needs),
    /// The connection ended; why, for the log.
    Ended(String),
    Close,
}

/// What the add-ons that are on need of the line (module doc, When there is a line).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Needs {
    /// None has code.
    #[default]
    Nothing,
    /// The line while a game runs.
    Games,
    /// The line all the time: one works in the background.
    Always,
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
        });
        let keeper = Keeper {
            name,
            start,
            line: Arc::clone(&line),
            client: None,
            sent: HashSet::new(),
            running: Vec::new(),
            needs: Needs::Nothing,
            since: clock.now(),
            clock,
            tried: None,
            does,
            later: VecDeque::new(),
        };
        thread::Builder::new().name("bsp-host-link".into()).spawn(move || keeper.run())?;
        Ok(Self(line))
    }

    /// What add-ons say goes to `heard` from now on, which gives the number of the newest message.
    pub fn listen(&self, heard: impl Fn(FromHost) -> u64 + Send + Sync + 'static) {
        *self.0.heard.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(heard));
    }

    /// What the add-ons that are on need.
    pub fn needs(&self, needs: Needs) {
        self.0.does(Do::Needs(needs));
    }

    /// Tells the host something; never waits.
    pub fn tell(&self, message: ToHost) {
        self.0.does(Do::Say(Box::new(message)));
    }

    /// The code of `game`, in its add-on.
    pub fn code(&self, game: &'static Game) -> Arc<dyn GameCode> {
        Arc::new(HostCode { line: Arc::clone(&self.0), game })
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
                    Err(fault) => GameAnswer::Gone(fault.text),
                };
                if let GameAnswer::Said(said) = &mut answer {
                    said.step = step;
                }
                self.answer(ask, answer);
            }
            FromHost::Order { .. } | FromHost::Release(_) | FromHost::Silent(_) => {
                self.hear(said);
            }
            _ => {}
        }
    }
}

/// A game's code on the other side of the line.
struct HostCode {
    line: Arc<Line>,
    game: &'static Game,
}

impl GameCode for HostCode {
    fn ask(&self, ask: GameAsk) -> GameAnswer {
        let number = self.line.asked.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = mpsc::channel();
        self.line.waiting.lock().unwrap_or_else(PoisonError::into_inner).insert(number, answer);
        let (game, data) = (self.game.id.to_owned(), Blob(encode(&ask)));
        self.line.does(Do::Say(Box::new(ToHost::Heard { ask: number, game, data })));
        answered.recv_timeout(ANSWER_WAIT).unwrap_or_else(|_| {
            self.line.waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&number);
            GameAnswer::Gone("the add-on did not answer".to_owned())
        })
    }
}

/// The thread's side.
struct Keeper {
    name: String,
    start: StartHost,
    line: Arc<Line>,
    client: Option<HostClient>,
    /// The questions the host has.
    sent: HashSet<u64>,
    /// The games that run, as the engine said last.
    running: Vec<GameRun>,
    needs: Needs,
    /// When the connection was made.
    since: Timestamp,
    /// When the host was last looked for in vain, or did not live long.
    tried: Option<Timestamp>,
    clock: Arc<dyn Clock>,
    does: Receiver<Do>,
    /// What came while the host was looked for.
    later: VecDeque<Do>,
}

impl Keeper {
    fn run(mut self) {
        loop {
            let is_idle = self.client.is_some() && !self.is_wanted();
            let next = match self.later.pop_front() {
                Some(next) => Ok(next),
                None if is_idle => self.does.recv_timeout(IDLE),
                None => self.does.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(Do::Say(message)) => self.say(&message),
                Ok(Do::Needs(needs)) => self.needs(needs),
                Ok(Do::Ended(why)) => self.ended(&why),
                Err(RecvTimeoutError::Timeout) => {
                    self.client = None;
                    self.sent.clear();
                }
                Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => {
                    self.nobody("the recorder ends");
                    return;
                }
            }
        }
    }

    /// Whether there has to be a line without anything to say.
    fn is_wanted(&self) -> bool {
        match self.needs {
            Needs::Nothing => false,
            Needs::Games => !self.running.is_empty(),
            Needs::Always => true,
        }
    }

    fn needs(&mut self, needs: Needs) {
        self.needs = needs;
        if self.client.is_none() && self.is_wanted() {
            // One is on since this moment: its game runs already, or it works without one.
            self.say(&ToHost::Running(self.running.clone()));
        }
    }

    fn say(&mut self, message: &ToHost) {
        if let ToHost::Running(runs) = message {
            self.running.clone_from(runs);
        }
        // That no game runs is no reason to start a host.
        let is_silence = matches!(message, ToHost::Running(runs) if runs.is_empty());
        if self.client.is_none() && is_silence && !self.is_wanted() {
            return;
        }
        let ask = if let ToHost::Heard { ask, .. } = message { Some(*ask) } else { None };
        let is_new = self.client.is_none();
        let sent = self.reach().and_then(|client| {
            // A new line said which game runs.
            if is_new && matches!(message, ToHost::Running(_)) {
                return Ok(());
            }
            client.send(message).map_err(|error| error.to_string())
        });
        match (sent, ask) {
            (Ok(()), Some(ask)) => {
                self.sent.retain(|own| {
                    let waiting = self.line.waiting.lock();
                    waiting.unwrap_or_else(PoisonError::into_inner).contains_key(own)
                });
                self.sent.insert(ask);
            }
            (Ok(()), None) => {}
            (Err(why), Some(ask)) => self.line.answer(ask, GameAnswer::Gone(why)),
            (Err(why), None) => tracing::debug!("the add-on host was not told: {why}"),
        }
    }

    /// The connection, made if there is none and one is needed.
    fn reach(&mut self) -> Result<&HostClient, String> {
        if self.client.is_none() {
            if self.needs == Needs::Nothing {
                return Err("no add-on is on".to_owned());
            }
            if self.tried.is_some_and(|tried| self.clock.now().since(tried) < LIVES) {
                return Err("the add-on host does not run".to_owned());
            }
            match self.find() {
                Ok(client) => {
                    (self.tried, self.since) = (None, self.clock.now());
                    self.client = Some(client);
                }
                Err(error) => {
                    self.tried = Some(self.clock.now());
                    tracing::warn!("the add-on host was not reached: {error}");
                    return Err(error.to_string());
                }
            }
        }
        self.client.as_ref().ok_or_else(|| "the add-on host does not run".to_owned())
    }

    /// Finds the host, starting it when none answers, and says who is there.
    fn find(&mut self) -> Result<HostClient, IpcError> {
        let mut tries = 0;
        let client = loop {
            match self.connect() {
                Ok(client) => break client,
                Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    if tries == 0 {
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
        client.send(&ToHost::Hello { who: Who::Recorder, contract: CONTRACT })?;
        client.send(&ToHost::Running(self.running.clone()))?;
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
        self.nobody("the add-on host ended");
        self.line.hear(FromHost::Silent(String::new()));
        let now = self.clock.now();
        self.tried = (now.since(self.since) < LIVES).then_some(now);
        if self.is_wanted() {
            self.say(&ToHost::Running(self.running.clone()));
        }
    }

    /// Whoever waits for an answer of this connection hears that there is none.
    fn nobody(&mut self, why: &str) {
        self.client = None;
        for ask in self.sent.drain() {
            self.line.answer(ask, GameAnswer::Gone(why.to_owned()));
        }
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
