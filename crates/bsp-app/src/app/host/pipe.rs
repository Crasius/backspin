//! The line to `Backspin Host.exe` over its pipe ([`bsp_ipc::HostPipe`]).
//!
//! One thread (`bsp-app-host`) finds the pipe and starts the host beside the app when none answers;
//! the frame's thread only puts messages into a channel and takes what came.
//!
//! - **Starting.** Windows announces no pipe that opens, so the thread tries again with a growing
//!   pause ([`pause`]), at most [`TRIES`] times (about 15 s: the first start compiles the add-ons).
//!   What is said meanwhile waits. Views are not among it: the places show all of theirs again to
//!   a host that says Welcome ([`ui_view::places`]).
//! - **A host that ends** is started again at once, but one that did not live [`LIVES`] is not: then
//!   the line is down with the reason, and the user tries again.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use backspin_contract::CONTRACT;
use backspin_contract::link::{FromHost, ToHost, Who};
use bsp_i18n::kept;
use bsp_ipc::{DisconnectReason, HostClient, HostEvent, IpcError};
use ui_view::Link;

use super::Wake;
use super::line::{Line, State, needs_host};

const TRIES: u32 = 24;
const FIRST_PAUSE: Duration = Duration::from_millis(50);
const MAX_PAUSE: Duration = Duration::from_secs(1);
/// How long a host lives at least that is started again by itself (our own number).
const LIVES: Duration = Duration::from_secs(20);

enum Do {
    Start,
    Say(Box<ToHost>),
    /// The connection ended; why, for the log.
    Ended(String),
    /// Nothing needs the host any more.
    Rest,
    Close,
}

pub struct Pipe {
    to: Sender<Do>,
    from: Receiver<FromHost>,
    state: Arc<Mutex<State>>,
}

impl Pipe {
    /// The line to the host at `exe` over the pipe `name`; nothing starts yet.
    pub fn new(name: String, exe: PathBuf, wake: Wake) -> Self {
        let (to, does) = mpsc::channel();
        let (says, from) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::Quiet));
        let keeper = Keeper { name, exe, says, wake, own: to.clone(), state: Arc::clone(&state) };
        let thread = std::thread::Builder::new().name("bsp-app-host".to_owned());
        if let Err(error) = thread.spawn(move || keeper.run(&does)) {
            *state.lock().unwrap_or_else(PoisonError::into_inner) =
                State::Down(error.to_string().into());
        }
        Self { to, from, state }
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
        let _ended = self.to.send(Do::Say(Box::new(message)));
    }

    fn receive(&self) -> Option<FromHost> {
        self.from.try_recv().ok()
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
    exe: PathBuf,
    says: Sender<FromHost>,
    wake: Wake,
    own: Sender<Do>,
    state: Arc<Mutex<State>>,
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
        while let Ok(next) = does.recv() {
            match next {
                Do::Close => return,
                Do::Rest => {
                    if client.take().is_some() {
                        self.set(State::Quiet);
                    }
                }
                Do::Say(message) => {
                    if let Some(client) = &client {
                        say(client, &message);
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
                    client = match self.find(does, vec![*message]) {
                        Found::Closed => return,
                        found => self.took(found),
                    };
                    since = Instant::now();
                }
                Do::Start if client.is_some() => {}
                Do::Start => {
                    client = match self.find(does, Vec::new()) {
                        Found::Closed => return,
                        found => self.took(found),
                    };
                    since = Instant::now();
                }
                Do::Ended(why) => {
                    client = None;
                    tracing::warn!(why, "the add-on host ended");
                    if since.elapsed() < LIVES {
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
                self.set(State::Up);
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
    fn find(&self, does: &Receiver<Do>, mut waiting: Vec<ToHost>) -> Found {
        self.set(State::Starting);
        for tries in 0..TRIES {
            match self.connect() {
                Ok(client) => {
                    say(&client, &ToHost::Hello { who: Who::App, contract: CONTRACT });
                    let is_view = |message: &ToHost| {
                        matches!(
                            message,
                            ToHost::Show { .. } | ToHost::Hide(_) | ToHost::Act { .. }
                        )
                    };
                    waiting.iter().filter(|said| !is_view(said)).for_each(|said| {
                        say(&client, said);
                    });
                    return Found::Client(client);
                }
                Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                    if tries == 0
                        && let Err(error) = crate::platform::start_recorder(&self.exe)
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
                    Ok(Do::Say(message)) => waiting.push(*message),
                    Ok(Do::Start | Do::Ended(_) | Do::Rest) => {}
                    Ok(Do::Close) | Err(RecvTimeoutError::Disconnected) => return Found::Closed,
                    Err(RecvTimeoutError::Timeout) => break,
                }
            }
        }
        Found::Nothing(kept!("addon.no_answer"))
    }

    fn connect(&self) -> Result<HostClient, IpcError> {
        let (says, wake, own) = (self.says.clone(), Arc::clone(&self.wake), self.own.clone());
        HostClient::connect(&self.name, move |event| match event {
            HostEvent::Notice(message) => {
                // The frame's end is gone with the app.
                if says.send(message).is_ok() {
                    wake();
                }
            }
            HostEvent::Disconnected(DisconnectReason::Stopped) => {}
            HostEvent::Disconnected(why) => {
                let _closed = own.send(Do::Ended(format!("{why:?}")));
            }
        })
    }
}
