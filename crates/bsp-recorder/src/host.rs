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
//!   start. One that had `keeper::MOST_TRIES` of them end on it hears [`GameAnswer::Gone`], as does one
//!   that waited `PATIENCE`, that whoever asked no longer waits for ([`GameCode::stop`]), or that
//!   no add-on that is on can answer. Bound: every source has one question open.
//! - **One thread** (`bsp-host-link`, `keeper`) finds the host, starts it when none answers and
//!   sends; nobody else waits for it but the threads that asked.

mod keeper;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use backspin_contract::clip::ClipId;
use backspin_contract::link::{Answered, FromHost, ToHost};
use backspin_contract::op::FaultKind;
use backspin_contract::{Blob, CONTRACT, decode, encode};
use bsp_games::Needs;
use bsp_integration::{Game, GameAnswer, GameAsk, GameCode};
use bsp_ipc::ClientId;
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::packages::arriving;

use crate::tray::Balloon;
use crate::tray::added;

/// The longest a source waits for an answer (our own number): a host that starts anew needs a
/// second or two, one that died young [`keeper::LIVES`] more, and an add-on that hangs is ended long before.
const PATIENCE: Duration = Duration::from_secs(60);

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
    keeper: Mutex<Option<JoinHandle<()>>>,
}

enum Do {
    Say(Box<ToHost>),
    Needs(Needs),
    /// An app has a line to a host now, or it left.
    App(ClientId, bool),
    /// A host has something to put back, and this hears that it did.
    PutBack(Box<dyn FnOnce() + Send>),
    /// A question has its answer, or nobody waits for one any more.
    Settled(u64),
    /// The add-on ended on a question; why, for the log.
    Again(u64, String),
    /// The host took the connection of this number: it reads what comes.
    Welcome(u64),
    /// The host has this clip, and told everybody who listens.
    Took(ClipId),
    /// The connection of this number ended; why, for the log.
    Ended(u64, String),
    Close,
    /// Does what the end of the wait does, if anything is waited for, and says when that and all
    /// before it is done: whether there is a line.
    #[cfg(test)]
    Look(Sender<bool>),
}

impl HostLink {
    /// The line to the host at the pipe `name`, which `start` starts; nothing starts yet. In the file
    /// `untold` stand the clips the last recorder could tell nobody of.
    pub fn new(
        name: String,
        start: StartHost,
        clock: Arc<dyn Clock>,
        untold: PathBuf,
    ) -> io::Result<Self> {
        let (to, does) = mpsc::channel();
        let line = Arc::new(Line {
            to,
            waiting: Mutex::default(),
            asked: AtomicU64::new(0),
            heard: Mutex::default(),
            told: Mutex::default(),
            keeper: Mutex::default(),
        });
        let keeper = keeper::spawn((name, start), Arc::clone(&line), (clock, does), untold)?;
        *line.keeper() = Some(keeper);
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

    /// Whether `app` has a line to a host: it says so of every new one, and leaves. One more place
    /// to say which games run (`keeper`, A host that runs already).
    pub fn app_has_host(&self, app: ClientId, is_there: bool) {
        self.0.does(Do::App(app, is_there));
    }

    /// Has a host put back what an installation left that the PC went down in, if one did, and does
    /// `then` once that is over: the packages are others from there on.
    pub fn put_back(&self, paths: &AppPaths, then: impl FnOnce() + Send + 'static) {
        if arriving::is_unfinished(paths) {
            self.0.does(Do::PutBack(Box::new(then)));
        }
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

    /// Ends the line; whoever waits for an answer hears that nobody is there. The clips it still has
    /// to tell of are written down when this returns.
    pub fn close(&self) {
        self.0.does(Do::Close);
        let keeper = self.0.keeper().take();
        // One that panicked said so already.
        let _panicked = keeper.map(JoinHandle::join);
    }
}

impl Line {
    fn does(&self, next: Do) {
        // The thread ends with the recorder.
        let _ended = self.to.send(next);
    }

    fn keeper(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        self.keeper.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// One message of the host on the connection `number`, on that one's thread.
    fn notice(&self, number: u64, said: FromHost) {
        match said {
            FromHost::Welcome { contract, .. } if contract == CONTRACT => {
                self.does(Do::Welcome(number));
            }
            FromHost::Welcome { contract, .. } => {
                tracing::warn!("the add-on host speaks contract {contract}, not {CONTRACT}");
            }
            FromHost::Took(clip) => self.does(Do::Took(clip)),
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

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
