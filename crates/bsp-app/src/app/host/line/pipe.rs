//! The line to `Backspin Host.exe` over its pipe ([`bsp_ipc::HostPipe`]).
//!
//! One thread (`bsp-app-host`) finds the pipe and starts the host beside the app when none answers;
//! the frame's thread only puts messages into a channel and takes what came.
//!
//! - **Starting.** Windows announces no pipe that opens, so the thread tries again with a growing
//!   pause ([`pause`]), at most [`TRIES`] times (about 15 s: the first start compiles the add-ons).
//!   What the user does meanwhile waits ([`Waiting`]).
//! - **A line has a number**, and what goes over it counts for that line alone. Of a line that is
//!   gone nothing is taken any more, however much of it still waits for a frame: its jobs and
//!   questions would stand in the app with nobody behind them. In the same way a host never gets
//!   what was meant for the one before it ([`is_for_one_line`]): each numbers its questions from
//!   the start, and the places show all their views again to a host that says Welcome
//!   ([`ui_view::places`]). What the app says belongs to the line it last took a word from, also
//!   while a newer one is there already: until its Welcome is taken, the app speaks of the host
//!   before. Only that clips or pictures changed stays true without the host. The word that a line
//!   ended names it too: it may come after the line was let go and the next one is there.
//! - **A host that ends** is started again at once, but one that did not live [`LIVES`] is not:
//!   then the line is down with the reason, and the user tries again. A host on its way out still
//!   takes a line for a moment, since the places of its pipe go one after the other: one that was
//!   there already, that nobody started for this line, and that ends soon says nothing of the next,
//!   which is started at once; [`MOST_LEAVING`] in a row at most.

use std::cell::Cell;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, SPEAKS, ToHost, Who};
use bsp_i18n::kept;
use bsp_ipc::{DisconnectReason, HostClient, HostEvent, IpcError};
use ui_view::Link;

use super::{Line, State, needs_host};
use crate::app::host::Wake;

const TRIES: u32 = 24;
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const MAX_PAUSE: Duration = Duration::from_secs(1);
/// How long a host lives at least that is started again by itself (our own number).
const LIVES: Duration = Duration::from_secs(20);
/// How many hosts on their way out the line may meet in a row (our own number): as many as a pipe
/// has places.
const MOST_LEAVING: u32 = 4;
/// The most messages that wait for a host that starts: as many as its pipe holds.
const MOST_WAITING: usize = 4096;
/// The number while there is no line.
const NO_LINE: u64 = 0;

/// A message and the line it was said on ([`NO_LINE`] without one).
struct Said<T> {
    line: u64,
    message: T,
}

enum Do {
    Start,
    Say(Box<Said<ToHost>>),
    /// The line of this number ended; why, for the log.
    Ended(u64, String),
    /// Nothing needs the host any more.
    Rest,
    Close,
}

/// Starts the host without waiting for it.
pub type Start = Box<dyn Fn() -> io::Result<()> + Send>;

pub struct Pipe {
    to: Sender<Do>,
    from: Receiver<Said<FromHost>>,
    state: Arc<Mutex<State>>,
    /// The number of the line there is.
    line: Arc<AtomicU64>,
    /// The number of the last line the app took a message from.
    heard: Cell<u64>,
}

/// Whether `message` speaks of something one host numbered or was shown, and says nothing to the
/// next one.
fn is_for_one_line(message: &ToHost) -> bool {
    matches!(
        message,
        ToHost::Show { .. }
            | ToHost::Hide(_)
            | ToHost::Act { .. }
            | ToHost::Answer { .. }
            | ToHost::Progress { .. }
            | ToHost::CancelJob(_)
    )
}

/// Whether what a host said stays true once it is gone: it is on the disk.
fn outlives_its_line(message: &FromHost) -> bool {
    matches!(message, FromHost::ClipsChanged(_) | FromHost::PictureKept { .. })
}

/// The next of `said` that counts: of the line there is by `line` once it was taken, for a new one
/// may come while the old notices are passed over.
fn next(
    mut said: impl Iterator<Item = Said<FromHost>>,
    line: &AtomicU64,
) -> Option<Said<FromHost>> {
    let is_ours = |said: &Said<FromHost>| {
        said.line == line.load(Ordering::Acquire) || outlives_its_line(&said.message)
    };
    said.find(is_ours)
}

/// What the user does while the host starts. Clips that changed are told as one message, and of the
/// rest at most [`MOST_WAITING`] wait.
#[derive(Default)]
struct Waiting(Vec<ToHost>);

impl Waiting {
    fn add(&mut self, message: ToHost) {
        if is_for_one_line(&message) {
            return;
        }
        if matches!(message, ToHost::ClipsChanged(_)) {
            let is_it = |own: &&mut ToHost| matches!(own, ToHost::ClipsChanged(_));
            if let Some(own) = self.0.iter_mut().find(is_it) {
                // Any clip may have.
                *own = ToHost::ClipsChanged(Vec::new());
                return;
            }
        }
        if self.0.len() == MOST_WAITING {
            tracing::warn!("too much waits for the add-on host; the newest is left out");
            return;
        }
        self.0.push(message);
    }
}

impl Pipe {
    /// The line over the pipe `name` to the host that `start` starts; nothing starts yet.
    pub fn new(name: String, start: Start, wake: Wake) -> Self {
        let (to, does) = mpsc::channel();
        let (says, from) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::Quiet));
        let line = Arc::new(AtomicU64::new(NO_LINE));
        let keeper = Keeper {
            name,
            start,
            says,
            wake,
            own: to.clone(),
            state: Arc::clone(&state),
            made: Cell::new(NO_LINE),
            line: Arc::clone(&line),
            was_there: Cell::new(false),
        };
        let thread = std::thread::Builder::new().name("bsp-app-host".to_owned());
        if let Err(error) = thread.spawn(move || keeper.run(&does)) {
            *state.lock().unwrap_or_else(PoisonError::into_inner) =
                State::Down(error.to_string().into());
        }
        Self { to, from, state, line, heard: Cell::new(NO_LINE) }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // The thread may have ended before.
        let _ended = self.to.send(Do::Close);
    }
}

impl Link for Pipe {
    fn send(&self, message: ToHost) {
        let _ended = self.to.send(Do::Say(Box::new(Said { line: self.heard.get(), message })));
    }

    fn receive(&self) -> Option<FromHost> {
        let Said { line, message } = next(self.from.try_iter(), &self.line)?;
        self.heard.set(self.heard.get().max(line));
        Some(message)
    }
}

impl Line for Pipe {
    fn state(&self) -> State {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn start(&self) {
        if matches!(self.state(), State::Quiet | State::Down(_)) {
            let _ended = self.to.send(Do::Start);
        }
    }

    fn rest(&self) {
        let _ended = self.to.send(Do::Rest);
    }
}

/// The thread's side.
struct Keeper {
    name: String,
    start: Start,
    says: Sender<Said<FromHost>>,
    wake: Wake,
    own: Sender<Do>,
    state: Arc<Mutex<State>>,
    /// The number of the last line.
    made: Cell<u64>,
    /// [`Pipe::line`].
    line: Arc<AtomicU64>,
    /// Whether the host was there already, and nobody started it for the last line.
    was_there: Cell<bool>,
}

/// What came of looking for the host.
enum Found {
    Client(HostClient),
    Nothing(bsp_i18n::Kept),
    /// The app closes.
    Closed,
}

/// The pause after `tries` tries.
fn pause(tries: u32) -> Duration {
    FIRST_PAUSE.saturating_mul(1 << tries.min(8)).min(MAX_PAUSE)
}

fn say(client: &HostClient, message: &ToHost) {
    if let Err(error) = client.send(message) {
        tracing::warn!(%error, "a message did not reach the add-on host");
    }
}

#[expect(clippy::disallowed_methods, reason = "a program outside starts on the real clock")]
impl Keeper {
    fn set(&self, state: State) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
        (self.wake)();
    }

    fn run(self, does: &Receiver<Do>) {
        let mut client: Option<HostClient> = None;
        let mut since = Instant::now();
        let mut leaving = 0;
        while let Ok(next) = does.recv() {
            match next {
                Do::Close => return,
                Do::Rest => {
                    if client.take().is_some() {
                        self.line.store(NO_LINE, Ordering::Release);
                        self.set(State::Quiet);
                    }
                }
                Do::Say(said) => {
                    let Said { line, message } = *said;
                    if let Some(client) = &client {
                        if line == self.made.get() || !is_for_one_line(&message) {
                            say(client, &message);
                        }
                        continue;
                    }
                    if !needs_host(&message) {
                        continue;
                    }
                    // After a failure only the user's own start tries again.
                    let is_down = matches!(
                        *self.state.lock().unwrap_or_else(PoisonError::into_inner),
                        State::Down(_)
                    );
                    if is_down {
                        continue;
                    }
                    let mut waiting = Waiting::default();
                    waiting.add(message);
                    client = match self.find(does, waiting) {
                        Found::Closed => return,
                        found => self.took(found),
                    };
                    since = Instant::now();
                }
                Do::Start if client.is_some() => {}
                Do::Start => {
                    client = match self.find(does, Waiting::default()) {
                        Found::Closed => return,
                        found => self.took(found),
                    };
                    since = Instant::now();
                }
                // Of one that was let go, or of the one before this: about nobody.
                Do::Ended(line, _) if client.is_none() || line != self.made.get() => {}
                Do::Ended(_, why) => {
                    client = None;
                    tracing::warn!(why, "the add-on host ended");
                    let is_young = since.elapsed() < LIVES;
                    let was_leaving = is_young && self.was_there.get() && leaving < MOST_LEAVING;
                    leaving = if was_leaving { leaving + 1 } else { 0 };
                    if is_young && !was_leaving {
                        self.set(State::Down(kept!("addon.program_ended")));
                    } else {
                        // Fails only once the app closes.
                        let _closed = self.own.send(Do::Start);
                    }
                }
            }
        }
    }

    fn took(&self, found: Found) -> Option<HostClient> {
        match found {
            Found::Client(client) => {
                self.set(State::Up(self.made.get()));
                Some(client)
            }
            Found::Nothing(why) => {
                self.set(State::Down(why));
                None
            }
            Found::Closed => None,
        }
    }

    /// Finds the host, starting it when none answers, and says Hello and what waited.
    fn find(&self, does: &Receiver<Do>, mut waiting: Waiting) -> Found {
        self.set(State::Starting);
        self.was_there.set(true);
        for tries in 0..TRIES {
            match self.connect() {
                Ok(client) => {
                    say(
                        &client,
                        &ToHost::Hello { who: Who::App, contract: CONTRACT, speaks: SPEAKS },
                    );
                    waiting.0.iter().for_each(|said| say(&client, said));
                    return Found::Client(client);
                }
                Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    if self.was_there.replace(false)
                        && let Err(error) = (self.start)()
                    {
                        return Found::Nothing(error.to_string().into());
                    }
                }
                // Every place at its pipe is taken, or it is on its way out.
                Err(IpcError::Busy) => {}
                Err(error) => return Found::Nothing(error.to_string().into()),
            }
            let until = Instant::now() + pause(tries);
            loop {
                match does.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(Do::Say(said)) => waiting.add(said.message),
                    Ok(Do::Start | Do::Ended(..) | Do::Rest) => {}
                    Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => return Found::Closed,
                    Err(RecvTimeoutError::Timeout) => break,
                }
            }
        }
        Found::Nothing(kept!("addon.no_answer"))
    }

    fn connect(&self) -> Result<HostClient, IpcError> {
        let (says, wake, own) = (self.says.clone(), Arc::clone(&self.wake), self.own.clone());
        let line = self.made.get() + 1;
        self.made.set(line);
        // Before the first message of it can come.
        self.line.store(line, Ordering::Release);
        let there = Arc::clone(&self.line);
        // The line there is may be a later one.
        let gone = move || {
            let _is_later =
                there.compare_exchange(line, NO_LINE, Ordering::AcqRel, Ordering::Acquire);
        };
        let lost = gone.clone();
        let made = HostClient::connect(&self.name, move |event| match event {
            HostEvent::Notice(message) => {
                // The frame's end is gone with the app.
                if says.send(Said { line, message }).is_ok() {
                    wake();
                }
            }
            HostEvent::Disconnected(DisconnectReason::Stopped) => {}
            HostEvent::Disconnected(why) => {
                lost();
                let _closed = own.send(Do::Ended(line, format!("{why:?}")));
            }
        });
        if made.is_err() {
            gone();
        }
        made
    }
}

#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
