//! The link's connector thread (`bsp-app-link`): it finds the recorder's pipe, starts the recorder
//! when told and hands each connected client to the UI side ([`super::Link`]). Opening the pipe
//! and starting a process never run on the UI thread (RS-DONT-06).
//!
//! # Looking
//! A look tries [`IpcClient::connect`] with a growing pause (from [`FIRST_PAUSE`] up to
//! [`MAX_PAUSE`]) until a recorder answers, then waits for the UI's next [`Control`]. What a try
//! that finds no pipe leads to is the look's [`Plan`] ([`after_absent`]): say that the recorder is
//! not running, start it, or restart it.
//!
//! # Starting
//! A started recorder that has not opened its pipe after [`RESTART_LOOKS`] tries is started again,
//! at most [`STARTS`] times in one look: a recorder whose predecessor still holds the
//! single-instance marker steps aside quietly (`bsp_recorder::run`), and so does an extra one while
//! the first still comes up, so a repeat is harmless. [`START_LOOKS`] tries after the last start
//! the link says that no recorder runs, and keeps looking.
//!
//! # Restarting
//! The recorder asked to stop closes the app's connection before it has gone: its other pipe
//! instances close a moment later and its marker goes last. A try in that moment can reach one of
//! the closing instances, and a recorder started in it finds the name taken or the marker held.
//! So a restart waits until the name has no instance left (`NotFound`) before it starts. A
//! recorder that still answers meanwhile is asked again to stop, through a connection of its own
//! that the UI never sees and that is kept until it closes. After [`GONE_LOOKS`] tries the restart
//! starts anyway, and a recorder that still answers after that goes to the UI, which shows its
//! version again.
//!
//! # Pauses
//! Between two tries of a look the connector waits on its control channel, for what comes first:
//! - **the leaving recorder's end**: its connection's reader thread sends [`Control::Left`], and
//!   the restart tries again at once;
//! - **the user's start** ([`Control::Start`]) or the app's close ([`Control::Close`]);
//! - **the pause's end** ([`Pause`]). Windows announces no pipe name that opens or goes, so a
//!   recorder that starts, and the last instances of one that leaves, are found by trying again
//!   on a timer. A walkthrough's stand-in passes the pauses itself: it knows when its pipe changed.
//!
//! Every count and pause here is our own number.

use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_i18n::{Kept, text};
use bsp_ipc::{ClientEvent, Command, IpcClient, IpcError, Notice};
use bsp_model::control::RunningGame;
use bsp_model::game::GameId;
use bsp_model::stats::{HealthIssue, RecorderState};

use super::{LinkState, Pause, Recorder};

/// The longest pause between two tries.
const MAX_PAUSE: Duration = Duration::from_secs(2);
const FIRST_PAUSE: Duration = Duration::from_millis(100);
/// Tries after a start before the recorder is started again (about 0.7 s with the pauses above).
pub(super) const RESTART_LOOKS: u32 = 3;
/// Starts in one look at most.
const STARTS: u32 = 3;
/// Tries after the last start before the link says the recorder did not come up (about 30 s).
const START_LOOKS: u32 = 20;
/// Tries a restart waits for the recorder asked to stop to go before it starts anyway (about 9 s).
const GONE_LOOKS: u32 = 8;

/// What the UI asks of the connector after it handed a client over.
pub(super) enum Control {
    /// Look for the pipe again.
    Look,
    /// Start the recorder, then look.
    Start,
    /// The recorder asked to stop closed the connection: start it again once it has gone.
    Restart,
    /// The connection to a recorder on its way out ended (module doc, Pauses).
    Left,
    /// The app closes: the connector ends.
    Close,
    /// A pause passed ([`Pause::Stepped`]).
    #[cfg(test)]
    Passed,
}

/// What the connector tells the UI.
pub(super) enum Report {
    Client(IpcClient),
    Event(ClientEvent),
    State(LinkState),
}

/// What a look does when a try finds no pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    /// Say that the recorder is not running.
    Find,
    /// Start the recorder.
    Start,
    /// Wait until the recorder asked to stop has gone, then start it.
    Restart,
    /// The recorder was started this many times.
    Started(u32),
    /// Say nothing new: a start failed (the state says why), or the link gave up.
    Wait,
}

/// A try that found no recorder to talk to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Absent {
    /// The name has no instance: no recorder serves it.
    Gone,
    /// The name has instances, none of them free: each has a client, or they still close.
    Busy,
}

/// What a look does after a try that found no recorder.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Start,
    SayOffline,
    Again,
}

/// What one try at the pipe found.
enum Try {
    Answered(IpcClient),
    Absent(Absent),
    /// The pipe refused us for another reason; the state says it.
    Refused,
}

/// The step after a try that found `absent`, `tries` tries after the look began or after its last
/// start, and the plan from then on (when a start fails, [`Plan::Wait`] instead).
fn after_absent(plan: Plan, absent: Absent, tries: u32) -> (Plan, Step) {
    match plan {
        Plan::Find => (Plan::Wait, Step::SayOffline),
        Plan::Start => (Plan::Started(1), Step::Start),
        Plan::Restart if absent == Absent::Gone || tries >= GONE_LOOKS => {
            (Plan::Started(1), Step::Start)
        }
        Plan::Started(starts) if tries == RESTART_LOOKS && starts < STARTS => {
            (Plan::Started(starts + 1), Step::Start)
        }
        Plan::Started(_) if tries == START_LOOKS => (Plan::Wait, Step::SayOffline),
        Plan::Restart | Plan::Started(_) | Plan::Wait => (plan, Step::Again),
    }
}

/// Whether a recorder that answers now is the one asked to stop, still on its way out.
fn waits_for_gone(plan: Plan, tries: u32) -> bool {
    plan == Plan::Restart && tries < GONE_LOOKS
}

/// The connector thread's state.
pub(super) struct Connector {
    pub(super) recorder: Recorder,
    pub(super) report: Sender<Report>,
    pub(super) latest: Arc<Mutex<Option<Notice>>>,
    pub(super) ctx: egui::Context,
    /// Into its own controls, for the reader thread of a leaving recorder's connection.
    pub(super) control: Sender<Control>,
}

impl Connector {
    /// Looks, hands the client over and waits for the UI's next request, until the app closes.
    /// The first look starts the recorder when no pipe answers, where it starts with the app.
    pub(super) fn run(mut self, controls: &Receiver<Control>) {
        let mut plan = if self.recorder.starts_with_app { Plan::Start } else { Plan::Find };
        loop {
            let Some(client) = self.look(controls, plan) else { return };
            self.send(Report::Client(client));
            plan = loop {
                match controls.recv() {
                    Ok(Control::Look) => break Plan::Find,
                    Ok(Control::Start) => break Plan::Start,
                    Ok(Control::Restart) => break Plan::Restart,
                    Ok(Control::Close) | Err(_) => return,
                    // Of a look that is over.
                    Ok(_) => {}
                }
            };
        }
    }

    /// The next control within the pause after `tries` tries; `Timeout` once it passed.
    fn pause(&self, controls: &Receiver<Control>, tries: u32) -> Result<Control, RecvTimeoutError> {
        match &self.recorder.pause {
            Pause::Timed => controls.recv_timeout(pause(tries)),
            #[cfg(test)]
            Pause::Stepped(_) => match controls.recv()? {
                Control::Passed => Err(RecvTimeoutError::Timeout),
                control => Ok(control),
            },
        }
    }

    /// Tries the pipe until a recorder answers; `None` when the app closed.
    fn look(&mut self, controls: &Receiver<Control>, mut plan: Plan) -> Option<IpcClient> {
        let mut tries: u32 = 0;
        let mut failure: Option<Kept> = None;
        // The connection to the recorder asked to stop, while it stands.
        let mut leaving: Option<IpcClient> = None;
        loop {
            let waits = waits_for_gone(plan, tries);
            // A recorder on its way out gets a connection the UI never hears of.
            let on_event: Box<dyn FnMut(ClientEvent) + Send> =
                if waits { Box::new(self.on_leaving()) } else { Box::new(self.on_event()) };
            match self.try_pipe(on_event, &mut leaving, &mut failure) {
                Try::Answered(client) if waits => {
                    // A closing instance never reads it; its connection closes all the same.
                    let _closing = client.send(&Command::Shutdown);
                    leaving = Some(client);
                }
                Try::Answered(client) => return Some(client),
                Try::Refused => {}
                Try::Absent(absent) => match after_absent(plan, absent, tries) {
                    (started, Step::Start) => {
                        leaving = None;
                        tries = 0;
                        plan = if self.start() { started } else { Plan::Wait };
                    }
                    (then, Step::SayOffline) => {
                        self.send(Report::State(LinkState::Offline));
                        plan = then;
                    }
                    (then, Step::Again) => plan = then,
                },
            }
            loop {
                match self.pause(controls, tries) {
                    // The end of a connection an earlier try already let go.
                    Ok(Control::Left) if leaving.is_none() => {}
                    Ok(Control::Close) | Err(RecvTimeoutError::Disconnected) => return None,
                    Ok(Control::Start) if matches!(plan, Plan::Find | Plan::Wait) => {
                        plan = Plan::Start;
                        break;
                    }
                    Ok(_) | Err(RecvTimeoutError::Timeout) => break,
                }
            }
            tries = tries.saturating_add(1);
        }
    }

    /// One try at the pipe; `on_event` hears the connection it opens. While the connection to a
    /// recorder asked to stop stands, that recorder has not gone. A refusal goes to the UI when
    /// its reason changed.
    fn try_pipe(
        &self,
        on_event: Box<dyn FnMut(ClientEvent) + Send>,
        leaving: &mut Option<IpcClient>,
        failure: &mut Option<Kept>,
    ) -> Try {
        if leaving.as_ref().is_some_and(IpcClient::is_connected) {
            return Try::Absent(Absent::Busy);
        }
        *leaving = None;
        match IpcClient::connect(&self.recorder.pipe, on_event) {
            Ok(client) => Try::Answered(client),
            Err(IpcError::Busy) => Try::Absent(Absent::Busy),
            Err(IpcError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                Try::Absent(Absent::Gone)
            }
            Err(error) => {
                let reason = reason(&error);
                if failure.as_ref() != Some(&reason) {
                    *failure = Some(reason.clone());
                    self.send(Report::State(LinkState::Failed(reason)));
                }
                Try::Refused
            }
        }
    }

    /// Starts the recorder; true when its process runs.
    fn start(&mut self) -> bool {
        match (self.recorder.start)() {
            Ok(()) => {
                self.send(Report::State(LinkState::Starting));
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.send(Report::State(LinkState::Missing));
                false
            }
            Err(error) => {
                self.send(Report::State(LinkState::Failed(error.to_string().into())));
                false
            }
        }
    }

    fn send(&self, report: Report) {
        if self.report.send(report).is_ok() {
            self.ctx.request_repaint();
        }
    }

    /// The reader thread's callback for the connection to a recorder on its way out: its end
    /// wakes the look (module doc, Pauses).
    fn on_leaving(&self) -> impl FnMut(ClientEvent) + Send + 'static {
        let control = self.control.clone();
        move |event| {
            if matches!(event, ClientEvent::Disconnected(_)) {
                // Fails only once the connector has ended.
                let _connector_gone = control.send(Control::Left);
            }
        }
    }

    /// The reader thread's callback for one connection.
    fn on_event(&self) -> impl FnMut(ClientEvent) + Send + 'static {
        let (report, latest, ctx) =
            (self.report.clone(), Arc::clone(&self.latest), self.ctx.clone());
        let mut seen = None;
        move |event| {
            let wakes = match event {
                ClientEvent::Notice(notice @ Notice::Status { .. }) => {
                    let wakes = shows_new(&mut seen, &notice);
                    *latest.lock().unwrap_or_else(PoisonError::into_inner) = Some(notice);
                    wakes
                }
                event => report.send(Report::Event(event)).is_ok(),
            };
            if wakes {
                ctx.request_repaint();
            }
        }
    }
}

/// What a status shows: its state, health, version, the running games (the quick settings'
/// tiles) and the replay buffer in whole seconds.
#[derive(PartialEq, Eq)]
struct Seen {
    state: RecorderState,
    health: Vec<HealthIssue>,
    version: String,
    running: Vec<RunningGame>,
    switched_off: Option<GameId>,
    buffer_seconds: i64,
}

/// Whether `notice` shows something `seen` did not; remembers it when it does.
fn shows_new(seen: &mut Option<Seen>, notice: &Notice) -> bool {
    let Notice::Status { state, stats, health, version, running, switched_off } = notice else {
        return true;
    };
    let buffer_seconds = stats.buffer_span.as_millis() / 1000;
    let same = seen.as_ref().is_some_and(|seen| {
        seen.state == *state
            && seen.health == *health
            && seen.version == *version
            && seen.running == *running
            && seen.switched_off == *switched_off
            && seen.buffer_seconds == buffer_seconds
    });
    if !same {
        *seen = Some(Seen {
            state: state.clone(),
            health: health.clone(),
            version: version.clone(),
            running: running.clone(),
            switched_off: switched_off.clone(),
            buffer_seconds,
        });
    }
    !same
}

/// Why the pipe refused us, in words the notice can show.
fn reason(error: &IpcError) -> Kept {
    match error {
        IpcError::ForeignServer { .. } => text!("state.foreign").into(),
        other => other.to_string().into(),
    }
}

/// The pause after `tries` failed tries: doubling from [`FIRST_PAUSE`] up to [`MAX_PAUSE`].
fn pause(tries: u32) -> Duration {
    FIRST_PAUSE.saturating_mul(1 << tries.min(5)).min(MAX_PAUSE)
}

#[cfg(test)]
mod tests {
    use bsp_ipc::Notice;
    use bsp_model::game::GameId;
    use bsp_model::settings::HotkeyAction;
    use bsp_model::stats::{HealthIssue, PipelineStats, RecorderState};
    use bsp_model::time::TimeSpan;

    use super::{
        Absent, GONE_LOOKS, MAX_PAUSE, Plan, RESTART_LOOKS, START_LOOKS, STARTS, Step,
        after_absent, pause, shows_new, waits_for_gone,
    };

    fn status(buffer_ms: i64, health: Vec<HealthIssue>) -> Notice {
        Notice::Status {
            state: RecorderState::Buffering { game: GameId::new("cs2") },
            stats: PipelineStats {
                buffer_span: TimeSpan::from_millis(buffer_ms),
                frames_captured: u64::try_from(buffer_ms).unwrap(),
                ..PipelineStats::default()
            },
            health,
            version: "0.1.0".to_owned(),
            running: Vec::new(),
            switched_off: None,
        }
    }

    /// The recorder sends a status a second while a game runs; only a change the window shows
    /// may wake it, so a full replay buffer behind a game asks for no frame.
    #[test]
    fn a_status_wakes_the_window_only_when_what_it_shows_changes() {
        let mut seen = None;
        assert!(shows_new(&mut seen, &status(1_000, Vec::new())), "the first status shows");
        assert!(!shows_new(&mut seen, &status(1_400, Vec::new())), "the same whole second");
        assert!(shows_new(&mut seen, &status(2_000, Vec::new())), "the buffer grew a second");
        let taken = vec![HealthIssue::HotkeyTaken { action: HotkeyAction::SaveClip }];
        assert!(shows_new(&mut seen, &status(2_000, taken.clone())), "a new health issue");
        assert!(!shows_new(&mut seen, &status(2_500, taken)), "counters alone show nothing");
        assert!(shows_new(&mut seen, &Notice::Gpus(Vec::new())), "other notices always wake");
    }

    #[test]
    fn the_pause_stays_at_its_bound_for_any_count() {
        assert_eq!(pause(u32::MAX), MAX_PAUSE);
    }

    #[test]
    fn a_restart_starts_once_the_stopped_recorder_s_pipe_has_gone_or_its_wait_ran_out() {
        assert!(waits_for_gone(Plan::Restart, 0), "a recorder that answers now is the old one");
        let closing = after_absent(Plan::Restart, Absent::Busy, 1);
        assert_eq!(closing, (Plan::Restart, Step::Again), "its instances still close");
        let gone = after_absent(Plan::Restart, Absent::Gone, 2);
        assert_eq!(gone, (Plan::Started(1), Step::Start));
        assert!(!waits_for_gone(Plan::Restart, GONE_LOOKS), "then one that answers is handed on");
        let ran_out = after_absent(Plan::Restart, Absent::Busy, GONE_LOOKS);
        assert_eq!(ran_out, (Plan::Started(1), Step::Start));
        assert!(!waits_for_gone(Plan::Start, 0), "a plain start hands on what answers");
    }

    #[test]
    fn a_start_whose_pipe_does_not_open_is_repeated_a_few_times_then_given_up() {
        assert_eq!(after_absent(Plan::Start, Absent::Busy, 0), (Plan::Started(1), Step::Start));
        let coming_up = after_absent(Plan::Started(1), Absent::Gone, RESTART_LOOKS - 1);
        assert_eq!(coming_up, (Plan::Started(1), Step::Again));
        let again = after_absent(Plan::Started(1), Absent::Gone, RESTART_LOOKS);
        assert_eq!(again, (Plan::Started(2), Step::Start), "the first may have stepped aside");
        let last = after_absent(Plan::Started(STARTS), Absent::Gone, RESTART_LOOKS);
        assert_eq!(last, (Plan::Started(STARTS), Step::Again), "at most {STARTS} starts");
        let gave_up = after_absent(Plan::Started(STARTS), Absent::Gone, START_LOOKS);
        assert_eq!(gave_up, (Plan::Wait, Step::SayOffline));
        assert_eq!(after_absent(Plan::Wait, Absent::Gone, 0), (Plan::Wait, Step::Again));
    }
}
