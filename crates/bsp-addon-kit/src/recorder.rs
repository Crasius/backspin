//! The recorder's word on games: an add-on that connects past this machine opens no connection
//! while the recorder reports a game, and none while it has no answer from the recorder. This link
//! is how an add-on hears it.
//!
//! The add-on is a client of the recorder's pipe, as the app is, and reads only its `Status`.
//! The recorder sends one whenever its state changes and, while a game runs, once a second; so
//! a game's start arrives by itself. While no game runs the recorder sends nothing: the add-on
//! asks ([`RecorderLink::ask`], at most once per [`POLL`]), and only when the answer decides
//! something. An idle add-on asks nothing and never wakes the recorder.
//!
//! Every report and the pipe's close go to the add-on's own handler ([`Heard`]), on the pipe's
//! reader thread; the add-on hands them to its own thread and calls [`RecorderLink::report`]
//! and [`RecorderLink::lost`] there. No recorder means no game known to be over: the link tries
//! the pipe again once per [`RECONNECT`].

use std::sync::Arc;

use bsp_ipc::{ClientEvent, Command, IpcClient, Notice};
use bsp_model::control::RunningGame;
use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, Timestamp};

/// The recorder is asked for its status at most this often (our own: two missed answers fit
/// into a game gate's five seconds).
pub const POLL: TimeSpan = TimeSpan::from_secs(2);
/// A missing recorder is looked for this often (our own).
pub const RECONNECT: TimeSpan = TimeSpan::from_secs(5);

/// What the link heard, for the add-on's handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The recorder reported its state and the games that run.
    State { state: RecorderState, running: Vec<RunningGame> },
    /// The pipe to the recorder closed.
    Lost,
}

/// The add-on's handler of what the link heard; it runs on the pipe's reader thread.
pub type OnHeard = Arc<dyn Fn(Heard) + Send + Sync>;

/// The pipe to the recorder (module doc).
pub struct RecorderLink {
    pipe: String,
    on: OnHeard,
    client: Option<IpcClient>,
    /// The recorder's last report on this connection said that no game runs.
    no_game: bool,
    asked_at: Option<Timestamp>,
    tried_at: Option<Timestamp>,
}

impl RecorderLink {
    /// A link to the recorder's pipe `pipe` (`bsp_ipc::default_pipe_name`); it connects at the
    /// first [`RecorderLink::connect`].
    pub fn new(pipe: String, on: OnHeard) -> Self {
        Self { pipe, on, client: None, no_game: false, asked_at: None, tried_at: None }
    }

    pub fn connected(&self) -> bool {
        self.client.as_ref().is_some_and(IpcClient::is_connected)
    }

    /// Opens the pipe when it is not open, at most once per [`RECONNECT`], and asks for the
    /// first status.
    pub fn connect(&mut self, now: Timestamp) {
        if self.connected() || self.tried_at.is_some_and(|at| now.since(at) < RECONNECT) {
            return;
        }
        self.tried_at = Some(now);
        let on = Arc::clone(&self.on);
        let connected = IpcClient::connect(&self.pipe, move |event| match event {
            ClientEvent::Notice(Notice::Status { state, running, .. }) => {
                on(Heard::State { state, running });
            }
            ClientEvent::Notice(_) => {}
            ClientEvent::Disconnected(_) => on(Heard::Lost),
        });
        match connected {
            Ok(client) => {
                tracing::info!("Connected to the recorder.");
                self.client = Some(client);
                self.asked_at = None;
                self.ask(now);
            }
            Err(error) => tracing::debug!("The recorder is not reachable: {error}"),
        }
    }

    /// Asks for the status when the last question is [`POLL`] old.
    pub fn ask(&mut self, now: Timestamp) {
        if self.asked_at.is_some_and(|at| now.since(at) < POLL) {
            return;
        }
        if let Some(client) = &self.client
            && client.send(&Command::QueryStatus).is_ok()
        {
            self.asked_at = Some(now);
        }
    }

    /// The add-on's thread took a report.
    pub fn report(&mut self, state: &RecorderState) {
        self.no_game = matches!(state, RecorderState::WaitingForGame);
    }

    /// The add-on's thread took the pipe's close.
    pub fn lost(&mut self) {
        tracing::info!("The recorder is gone.");
        self.client = None;
        self.no_game = false;
    }

    /// Whether the recorder is there and last said that no game runs. While this is false, an
    /// add-on bound to the clause opens no connection past this machine (module doc).
    pub fn no_game(&self) -> bool {
        self.connected() && self.no_game
    }
}
