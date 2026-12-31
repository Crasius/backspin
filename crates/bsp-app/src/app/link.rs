//! The app's end of the recorder link: a connector thread that finds the recorder's pipe (and
//! starts the recorder when told), and the UI side that holds the connected
//! [`IpcClient`], the recorder's last status and what the title row says about the link. The
//! settings page sends its commands through the link (`ui_settings::RecorderLink`).
//!
//! # Threads
//! - **The connector** (`bsp-app-link`, [`connector`]) tries the pipe until a recorder answers and
//!   hands the client to the UI. Then it waits for the UI's next request: look again (after a
//!   disconnect), start the recorder and look, or start it again once the recorder asked to stop
//!   has gone (a restart).
//! - **The client's reader** (`bsp_ipc`) calls back for every notice. A status replaces the one
//!   before it in a slot of one (the recorder sends one a second while a game runs, so a hidden
//!   window never piles them up) and wakes the UI only when what the window shows changed: the
//!   state, the health, the version or the replay buffer's length in whole seconds. Every other
//!   notice and the disconnect go through a channel and wake the UI.
//!
//! # States
//! [`LinkState`] is what the title row and the notice say: looking for the recorder, starting it,
//! connected, not running, missing from the app's folder, or failed with a reason. A recorder that
//! went away is looked for again but not started (the user may have stopped it); starting it again
//! is the notice's action, or happens after the user asked for a restart. The link hands a restart
//! to the connector as soon as the connection closes; the recorder may still be on its way out
//! then, and the connector waits for it ([`connector`], Restarting).

mod connector;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use bsp_i18n::Kept;
use bsp_ipc::{ClientEvent, Command, IpcClient, IpcError, Notice};
use bsp_model::control::RunningGame;
use bsp_model::game::GameId;
use bsp_model::stats::{HealthIssue, RecorderState};
use bsp_model::time::TimeSpan;
use ui_settings::RecorderLink;

use self::connector::{Connector, Control, Report};

/// How the app reaches the recorder.
pub struct Recorder {
    /// `bsp_ipc::default_pipe_name`, or a walkthrough's own.
    pub pipe: String,
    /// Where the recorder lies, for the notice when it is missing.
    pub exe: PathBuf,
    /// Starts it without waiting (`platform::start_recorder` in the app); `NotFound` when the
    /// file is not there.
    pub start: Box<dyn FnMut() -> io::Result<()> + Send>,
    /// Whether the first look starts it. Not under a profile (`bsp_model::profile`): the
    /// installed recorder may run, and two would record and listen to the same game. The user
    /// can still start it.
    pub starts_with_app: bool,
    pub pause: Pause,
}

/// How the pause between two tries at the pipe passes ([`connector`], Pauses).
#[derive(Default)]
pub enum Pause {
    /// On the system's timer: nothing announces a recorder that opens its pipe.
    #[default]
    Timed,
    /// The walkthrough's stand-in for the recorder says when one passed.
    #[cfg(test)]
    Stepped(Arc<Steps>),
}

/// The steps of a [`Pause::Stepped`], from the stand-in to the link that started last.
#[cfg(test)]
#[derive(Default)]
pub struct Steps(Mutex<Option<Sender<Control>>>);

#[cfg(test)]
impl Steps {
    /// The stand-in's pipe opened or closed: the next try finds it so.
    pub fn pipe_changed(&self) {
        self.pass(1);
    }

    /// A start stepped aside: the tries pass until the link starts it again.
    pub fn stepped_aside(&self) {
        self.pass(connector::RESTART_LOOKS);
    }

    /// Lets `pauses` pauses pass; a connector that waits for none forgets them.
    fn pass(&self, pauses: u32) {
        let to = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for _ in 0..pauses {
            // Fails only once the link has closed; nobody waits any more.
            let _closed = to.as_ref().map(|to| to.send(Control::Passed));
        }
    }

    fn lead_to(&self, control: Sender<Control>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(control);
    }
}

/// What the link is doing, as the title row and the notice say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// Looking for the recorder's pipe at start.
    Connecting,
    /// The recorder was started and has not opened its pipe yet.
    Starting,
    Connected,
    /// No recorder answers.
    Offline,
    /// The recorder's file is not in the app's folder.
    Missing,
    /// It could not be started, or the pipe refused us; the plain reason.
    Failed(Kept),
}

/// The recorder's last status, as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: RecorderState,
    /// What the replay buffer holds.
    pub buffer: TimeSpan,
    pub health: Vec<HealthIssue>,
    pub version: String,
    /// Every running game, the one in front first; empty from an older recorder.
    pub running: Vec<RunningGame>,
    /// The remembered game the user switched off whose window the recorder sees; it records
    /// nothing, and the quick settings offer to record it again.
    pub switched_off: Option<GameId>,
}

/// What [`Link::poll`] reports to the shell.
pub enum Event<'a> {
    /// A recorder answered; the link already asked for its status.
    Connected,
    Notice(&'a Notice),
    /// The recorder went away; what it told no longer holds.
    Disconnected,
}

/// The UI's side of the link.
pub struct Link {
    client: Option<IpcClient>,
    state: LinkState,
    status: Option<Status>,
    /// Counts the changes of `state` and `status`, so the shell rebuilds its words only then.
    revision: u64,
    /// The number of the last connection.
    connection: u64,
    /// The recorder was asked to stop: its disconnect starts a restart.
    restart_after_stop: bool,
    reports: Receiver<Report>,
    latest: Arc<Mutex<Option<Notice>>>,
    control: Sender<Control>,
    connector: Option<JoinHandle<()>>,
}

impl Link {
    /// Starts looking for `recorder`; the first look that finds no pipe starts it
    /// ([`Recorder::starts_with_app`]).
    pub fn start(recorder: Recorder, ctx: &egui::Context) -> Self {
        let (report, reports) = mpsc::channel();
        let (control, controls) = mpsc::channel();
        let latest = Arc::new(Mutex::new(None));
        #[cfg(test)]
        if let Pause::Stepped(steps) = &recorder.pause {
            steps.lead_to(control.clone());
        }
        let connector = Connector {
            recorder,
            report,
            latest: Arc::clone(&latest),
            ctx: ctx.clone(),
            control: control.clone(),
        };
        let connector = std::thread::Builder::new()
            .name("bsp-app-link".to_owned())
            .spawn(move || connector.run(&controls));
        let (state, connector) = match connector {
            Ok(handle) => (LinkState::Connecting, Some(handle)),
            Err(error) => (LinkState::Failed(error.to_string().into()), None),
        };
        Self {
            client: None,
            state,
            status: None,
            revision: 0,
            connection: 0,
            restart_after_stop: false,
            reports,
            latest,
            control,
            connector,
        }
    }

    /// Takes what arrived: hands each notice to `on` and keeps the last status. Call it every
    /// pass (`App::logic`).
    pub fn poll(&mut self, mut on: impl FnMut(Event<'_>)) {
        let latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(notice) = latest {
            let status = status_of(&notice);
            if status != self.status {
                self.status = status;
                self.revision += 1;
            }
            on(Event::Notice(&notice));
        }
        while let Ok(report) = self.reports.try_recv() {
            match report {
                Report::Client(client) => {
                    // A client that is gone already is noticed below; its queue is empty right
                    // after the connect, so it cannot be full.
                    let _gone = client.send(&Command::QueryStatus);
                    self.client = Some(client);
                    self.connection += 1;
                    self.set_state(LinkState::Connected);
                    on(Event::Connected);
                }
                Report::Event(ClientEvent::Notice(notice)) => on(Event::Notice(&notice)),
                Report::State(state) if self.client.is_none() => self.set_state(state),
                // A disconnect the client says itself (checked below); a look's state from
                // before the connect.
                Report::Event(ClientEvent::Disconnected(_)) | Report::State(_) => {}
            }
        }
        if self.client.as_ref().is_some_and(|client| !client.is_connected()) {
            self.client = None;
            self.status = None;
            let (state, control) = if std::mem::take(&mut self.restart_after_stop) {
                (LinkState::Starting, Control::Restart)
            } else {
                (LinkState::Offline, Control::Look)
            };
            self.set_state(state);
            self.revision += 1;
            self.tell(control);
            on(Event::Disconnected);
        }
    }

    pub fn state(&self) -> &LinkState {
        &self.state
    }

    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    /// The number of the connection there is, or was last: no recorder after it has the same.
    pub fn connection(&self) -> u64 {
        self.connection
    }

    /// Changes whenever [`Self::state`] or [`Self::status`] does.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The user asked for the recorder: start it and look for it.
    pub fn start_recorder(&mut self) {
        if self.client.is_none() {
            self.set_state(LinkState::Starting);
            self.tell(Control::Start);
        }
    }

    fn set_state(&mut self, state: LinkState) {
        if state != self.state {
            self.state = state;
            self.revision += 1;
        }
    }

    /// The user asked for a restart (another version runs): it stops, then starts again.
    pub fn restart_recorder(&mut self) {
        let Some(client) = &self.client else {
            self.start_recorder();
            return;
        };
        if client.send(&Command::Shutdown).is_ok() {
            self.restart_after_stop = true;
        }
    }

    fn tell(&self, control: Control) {
        // Fails only when the connector thread never started; the state already says so.
        let _connector_gone = self.control.send(control);
    }
}

/// The settings page sends through the connected client; without one every send fails as
/// disconnected.
impl RecorderLink for Link {
    fn send(&self, command: &Command) -> Result<(), IpcError> {
        RecorderLink::send(&self.client, command)
    }
}

impl Drop for Link {
    /// Ends the connector and disconnects.
    fn drop(&mut self) {
        self.tell(Control::Close);
        self.client = None;
        if let Some(connector) = self.connector.take() {
            // A panicked connector already reported through the panic hook.
            let _panicked = connector.join();
        }
    }
}

fn status_of(notice: &Notice) -> Option<Status> {
    let Notice::Status { state, stats, health, version, running, switched_off } = notice else {
        return None;
    };
    Some(Status {
        state: state.clone(),
        buffer: stats.buffer_span,
        health: health.clone(),
        version: version.clone(),
        running: running.clone(),
        switched_off: switched_off.clone(),
    })
}
