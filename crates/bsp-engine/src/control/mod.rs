//! The control thread (crate doc, Threads): owns the runs of the running games ([`run`]: each
//! game's session, settings, policy, events and replay buffer, whose stages run while it holds
//! the capture and are parked otherwise),
//! decides which run holds the capture ([`run::front`]), and everything else that is not on the
//! frame path. It wakes on its channel, at the latest every 250 ms while a
//! game runs and every watcher scan (1.5 s) otherwise, and on each wake:
//!
//! - takes a new input log's reader from its slot ([`Shared::input`]; `crate::clips::input`);
//! - takes new settings from the latest-value slot ([`Shared::settings`]) and applies them
//!   ([`settings`]): the clips folder, the game watcher (made with the first settings), the
//!   games' push integrations (`crate::gsi`), the settings each run's game runs on with its
//!   trigger policy and what the running pipeline does with a change of them (nothing, a live
//!   change or a restart), the runs' poll sources (`crate::poll`), stats-files sources
//!   (`crate::stats_files`) and log sources ([`log_tail`]);
//! - handles one message: a command (the recorder's detected games among them), a payload of a
//!   push integration, an update of a poll source, a stats-files source or a log source, a
//!   detector event, a disk or recording report;
//! - ticks the game watcher, which begins and ends runs, polls the focus while two or more runs
//!   exist and hands the capture to the run the holder rule names, polls each run's trigger
//!   policy, and once a second decides the health and publishes the status ([`ticks`]) and the
//!   integration status ([`integrations`]), and lets the holder's capture follow its display's
//!   colour when Windows or the watcher said it changed ([`ticks`], Display colour);
//! - follows a device loss of the holder's stages, their rebuild ([`live`], Device loss), and the
//!   resume of the holder's parked buffer ([`live`], Resume).
//!
//! The session state machine ([`session`]) decides what each input does to a run; [`effects`]
//! carries out its effects on the holder's pipeline ([`live`]) and the recordings, and hands the
//! capture from run to run; [`clips`] saves clips ([`cuts`]: once their last moment is there),
//! routes each event to the run of the game its source names and takes the disk thread's reports;
//! [`sources`] runs what hears the games beside their pictures (stats files, logs, match reports)
//! and tells what each game's sources do now;
//! [`games`] keeps the catalog and the detected games in step;
//! [`addons`] takes what the add-ons say and want; [`meter`] runs the Audio page's microphone meter
//! while the app asks for it; [`scope`] holds which processes and games the engine sees (all of
//! them, but in a test) and where it reads the focus; [`settings`] keeps each run on its game's
//! settings.
//!
//! **Commands** act on the holder's run: the hotkeys, the tray and the app act on the game in
//! front, and the recorder's status is the holder's. A manual clip, a bookmark and the
//! toggles without a run fail with "No game is running".

mod addons;
mod clips;
mod effects;
mod games;
mod late;
mod live;
mod meter;
mod run;
mod scope;
mod session;
mod settings;
mod sources;
mod ticks;

pub(crate) use addons::Mailbox;
pub use addons::{AddonDoor, RunBook, TellHost};
pub(crate) use run::front::MAX_RUNS;
pub(crate) use scope::Scope;
#[cfg(test)]
pub(crate) use {
    live::{Live, probe, stages},
    scope::{ScriptedFocus, TestStages},
};

#[cfg(test)]
mod detect_tests;
#[cfg(test)]
mod games_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod poll_tests;
#[cfg(test)]
mod push_tests;
#[cfg(test)]
mod runs_tests;

use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_audio::AudioCapture;
use bsp_capture::{ColourWatch, GameSighting, GameWatcher};
use bsp_events::log_tail::LogUpdate;
use bsp_events::poll::PollUpdate;
use bsp_events::report::ReportUpdate;
use bsp_events::stats_files::StatsUpdate;
use bsp_input::LogReader;
use bsp_integration::Said;
use bsp_model::clip::ClipKind;
use bsp_model::control::{MicLevel, PipelineCommand, PipelineEvent, PipelineSink, PipelineStatus};
use bsp_model::detect::Counts;
use bsp_model::event::Event;
use bsp_model::game::{DetectedGame, GameCatalog, GameId};
use bsp_model::ids::{ClipId, RecordingId};
use bsp_model::settings::{RateControl, RecordingSettings, Settings};
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;

use crate::clips::budget::DailyBudget;
use crate::clips::disk::{DiskReport, DiskThread};
use crate::clips::facets::FacetLog;
use crate::clips::known::{Ext, Known};
use crate::clips::sidecar::Draft;
use crate::clock::SharedClock;
use crate::devices::Devices;
use crate::engine::{GameCodes, HostSide};
use crate::gsi::Gsi;
use crate::health::HealthMonitor;
use crate::holds::Hold;
use crate::platform;
use crate::poll::Polls;
use crate::recording::RecordingRun;
use crate::recording::writer::RecordingOutcome;
use crate::stats::StageCounters;
use crate::stats_files::{Arrival, StatsWatch};

use self::clips::cuts;
use self::run::Run;
use self::run::front::Front;
use self::session::Input;
use self::sources::integrations::{self, Integrations};
use self::sources::push::Payloads;
use self::sources::{log_tail, polls, report, stats};

/// The control channel's bound (crate doc, Queues).
pub(crate) const CONTROL_MESSAGES: usize = 64;
/// The longest wait while a game runs: the trigger policy's 4 Hz.
const GAME_WAIT: Duration = Duration::from_millis(250);
const DISK_EVERY: TimeSpan = TimeSpan::from_secs(30);
/// How long a stop waits for a step of the disk thread before it takes its drive for one that
/// hangs, our own: far above a write beside a reader that never lets the drive idle.
const HANGS_AFTER: Duration = Duration::from_secs(10);
const GSI_RETRY_EVERY: TimeSpan = TimeSpan::from_secs(30);

/// What reaches the control thread.
pub(crate) enum ControlMessage {
    /// New settings wait in [`Shared::settings`].
    Settings,
    Command(PipelineCommand),
    /// What the code of a push game said of a payload, stamped on the payload's arrival.
    Gsi(GameId, Box<Said>, Timestamp),
    /// An update of a poll source's thread, stamped on arrival (`crate::poll`).
    Poll(Box<PollUpdate>, Timestamp),
    /// An update of the stats thread, stamped on arrival (`crate::stats_files`).
    Stats(Box<StatsUpdate>, Arrival),
    /// An update of a log source's tail thread, stamped on arrival ([`log_tail`]).
    Log(Box<LogUpdate>, Arrival),
    /// The result of a match report's fetch with the fetch's number, stamped on arrival
    /// ([`report`]).
    Report(Box<ReportUpdate>, u64, Arrival),
    /// An event of the HUD detector of a run of the game, stamped with its frame's time
    /// (`crate::detect`).
    Detected(GameId, Event),
    /// The numbers the HUD detector of a run of the game read, with the name of the form they
    /// stand in (`crate::detect`, Numbers).
    Counted(GameId, Counts, Arc<str>),
    /// What a source heard, with its hold until it is taken (`crate::holds`).
    Late(Box<ControlMessage>, Hold),
    Disk(DiskReport),
    Recording {
        run: u64,
        outcome: RecordingOutcome,
    },
    /// The pictures of recording `run` ended before it did, with the one of `at`; it waits for the
    /// sound of then (`crate::recording::writer`, End).
    PicturesEnded {
        run: u64,
        at: Timestamp,
    },
    /// A thread answered a cut; only a wake-up, the cut holds the answers ([`cuts`]).
    Cut,
    /// A level of the microphone meter ([`meter`]).
    MicLevel(MicLevel),
    /// The add-on host said something; only a wake-up ([`addons`]).
    Addons,
    /// Windows said the colour of the holder's display changed; only a wake-up, the colour
    /// watch holds the news ([`ticks`], Display colour).
    Colour,
    Shutdown,
}

/// What the API side and the control thread share.
pub(crate) struct Shared {
    pub(crate) status: Mutex<PipelineStatus>,
    /// The newest settings not yet applied; a newer value replaces an older one.
    pub(crate) settings: Mutex<Option<Settings>>,
    /// The newest hand-over of the input log not yet taken; a newer one replaces an older one.
    pub(crate) input: Mutex<Option<InputHandOver>>,
    /// What the add-on host said and the control thread has not taken yet ([`addons`]).
    pub(crate) addons: Mutex<Mailbox>,
    pub(crate) devices: Devices,
    /// Rung after each write of `status`, for the e2e tests' wait (`Engine::await_status`).
    #[cfg(test)]
    pub(crate) published: std::sync::Condvar,
}

/// What `Engine::set_input` hands over: the input log's reader, or `None` for no log any more.
pub(crate) struct InputHandOver(pub(crate) Option<LogReader>);

impl Shared {
    pub(crate) fn new(devices: Devices) -> Self {
        Self {
            status: Mutex::new(PipelineStatus::default()),
            settings: Mutex::new(None),
            input: Mutex::new(None),
            addons: Mutex::default(),
            devices,
            #[cfg(test)]
            published: std::sync::Condvar::new(),
        }
    }
}

/// Everything the control thread is started with.
pub(crate) struct ControlStart {
    pub(crate) paths: AppPaths,
    pub(crate) clock: SharedClock,
    pub(crate) sink: PipelineSink,
    pub(crate) shared: Arc<Shared>,
    pub(crate) sender: SyncSender<ControlMessage>,
    pub(crate) receiver: Receiver<ControlMessage>,
    pub(crate) scope: Scope,
    pub(crate) host: HostSide,
}

/// Starts the control thread, which starts the disk thread.
pub(crate) fn spawn(start: ControlStart) -> std::io::Result<JoinHandle<()>> {
    let ControlStart { paths, clock, sink, shared, sender, receiver, scope, host } = start;
    let reports = sender.clone();
    let disk = DiskThread::spawn(move |report| {
        // A closed channel is the engine's end; nobody waits for the report any more.
        let _closed = reports.send(ControlMessage::Disk(report));
    })?;
    thread::Builder::new().name("bsp-engine control".to_owned()).spawn(move || {
        let mut control = Control::new(paths, clock, sink, shared, sender, (disk, host));
        control.scope = scope;
        games::rebuild_catalog(&mut control);
        control.run(&receiver);
    })
}

/// The control thread's state (module doc).
struct Control {
    clock: SharedClock,
    sink: PipelineSink,
    shared: Arc<Shared>,
    sender: SyncSender<ControlMessage>,
    counters: Arc<StageCounters>,
    /// The data folders without the settings' clips folder.
    base_paths: AppPaths,
    paths: AppPaths,
    /// The settings as the recorder sent them ([`settings`], Effective settings).
    sent: Option<Settings>,
    /// The reader of the recorder's input log, once it handed one over (`crate::clips::input`).
    input: Option<LogReader>,
    /// The processes and games it sees: all of them, but in a test ([`scope`]).
    scope: Scope,
    /// The listed and the recorded detected games ([`games::rebuild_catalog`]).
    catalog: GameCatalog,
    /// Which games it was made of (`bsp_games::generation`).
    games: u64,
    /// Every detected game the engine and the recorder know, with the user's switches.
    detected: Vec<DetectedGame>,
    /// Made with the first settings, which follow the recorder's detected games, so the first
    /// scan knows every remembered game and its switch.
    watcher: Option<GameWatcher>,
    /// The switched-off game the watcher sees now ([`games::follow_switched_off`]).
    switched_off: Option<GameId>,
    /// One run per running game, at most [`run::front::MAX_RUNS`], in the order they began
    /// ([`run`]).
    runs: Vec<Run>,
    /// The running games whose run a third game ended, with their latest sighting, in the order
    /// they began to wait (`run::front`, Room; [`ticks`], Watcher).
    waiting: Vec<GameSighting>,
    /// Which run holds the capture, the focus and the order of the holders ([`run::front`]).
    front: Front,
    /// The holder's running recording and its number.
    recording: Option<(u64, RecordingRun)>,
    /// Stopped recordings whose writer has not reported yet.
    finishing: Vec<(u64, RecordingRun)>,
    /// The number of the last recording started.
    last_recording: u64,
    /// What the games' sources stated of their sessions, for the clips' facets.
    facets: FacetLog,
    budget: DailyBudget,
    disk: DiskThread,
    /// [`HANGS_AFTER`]; a test's own is none.
    patience: Duration,
    /// The games' code, wherever it runs.
    codes: GameCodes,
    /// The payloads of the push games on their way through their code ([`sources::push`]).
    payloads: Payloads,
    /// The clips that wait for their last moment ([`cuts`]).
    cuts: cuts::Cuts,
    /// What waits for something a game said before it ([`late`]).
    late: late::Late,
    /// What add-ons say is true of the running games ([`crate::clips::known`]).
    known: Known,
    /// What the add-ons want of the recorder ([`addons`]).
    addons: addons::Addons,
    gsi: Gsi,
    polls: Polls,
    stats: StatsWatch,
    log: log_tail::LogWatch,
    integrations: Integrations,
    health: HealthMonitor,
    /// When the holder's capture reads its display's colour again ([`ticks`], Display colour).
    colour: ColourWatch,
    /// The Audio page's microphone meter ([`meter`]).
    mic_meter: meter::MicMeter<AudioCapture>,
    disk_low: Option<ByteSize>,
    next_health: Timestamp,
    next_disk: Timestamp,
    next_gsi_retry: Timestamp,
    /// The state last published, for `StatusChanged`.
    state: RecorderState,
}

impl Control {
    fn new(
        paths: AppPaths,
        clock: SharedClock,
        sink: PipelineSink,
        shared: Arc<Shared>,
        sender: SyncSender<ControlMessage>,
        (disk, host): (DiskThread, HostSide),
    ) -> Self {
        let HostSide { codes, tell, runs } = host;
        let now = clock.now();
        let late = late::Late::default();
        let payloads =
            Payloads::new(sender.clone(), clock.clone(), Arc::clone(&codes), late.holds.clone());
        let wake = sender.clone();
        // A full channel wakes the thread anyway; the watch keeps the news for that wake.
        let colour = ColourWatch::new(move || {
            let _full_or_closed = wake.try_send(ControlMessage::Colour);
        });
        Self {
            clock,
            sink,
            shared,
            sender,
            counters: Arc::new(StageCounters::default()),
            paths: paths.clone(),
            base_paths: paths,
            sent: None,
            input: None,
            scope: Scope::default(),
            games: bsp_games::generation(),
            catalog: bsp_games::catalog(),
            detected: Vec::new(),
            watcher: None,
            switched_off: None,
            runs: Vec::new(),
            waiting: Vec::new(),
            front: Front::default(),
            recording: None,
            finishing: Vec::new(),
            last_recording: 0,
            facets: FacetLog::default(),
            budget: DailyBudget::default(),
            disk,
            patience: HANGS_AFTER,
            codes,
            payloads,
            cuts: cuts::Cuts::default(),
            late,
            known: Known::default(),
            addons: addons::Addons::new(tell, runs),
            gsi: Gsi::default(),
            polls: Polls::default(),
            stats: StatsWatch::default(),
            log: log_tail::LogWatch::default(),
            integrations: Integrations::default(),
            health: HealthMonitor::default(),
            colour,
            mic_meter: meter::MicMeter::default(),
            disk_low: None,
            next_health: now,
            next_disk: now,
            next_gsi_retry: now,
            state: RecorderState::default(),
        }
    }

    fn run(mut self, receiver: &Receiver<ControlMessage>) {
        loop {
            let message = self.receive(receiver);
            late::release(&mut self);
            games::follow_changed(&mut self);
            addons::take(&mut self, addons::Until::Piece);
            match message {
                Ok(ControlMessage::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(message) => {
                    // Whatever else waits: what an add-on said in the step this came in, or before
                    // the key.
                    if let Some(until) = addons::before(&message) {
                        addons::take(&mut self, until);
                    }
                    self.arrive(message);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.take_input();
            self.take_settings();
            late::release(&mut self);
            ticks::tick(&mut self);
            effects::follow_device(&mut self);
            addons::follow_games(&mut self);
        }
        self.shutdown(receiver);
    }

    /// The next message, at once or a timeout while something of the add-ons waits.
    fn receive(
        &self,
        receiver: &Receiver<ControlMessage>,
    ) -> Result<ControlMessage, RecvTimeoutError> {
        let message = match self.wait() {
            _ if addons::waits(self) => receiver.try_recv().map_err(|error| match error {
                TryRecvError::Empty => RecvTimeoutError::Timeout,
                TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            }),
            Some(wait) => receiver.recv_timeout(wait),
            None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        if matches!(message, Ok(ControlMessage::Addons)) {
            addons::woken(self);
        }
        message
    }

    /// How long to wait for a message: no limit before the first settings, a quarter second
    /// while a game runs, less when a clip waits no longer than that, the next watcher scan
    /// otherwise.
    fn wait(&self) -> Option<Duration> {
        self.sent.as_ref()?;
        let wait = if self.runs.is_empty() { scan_wait() } else { GAME_WAIT };
        let until = self.cuts.until().map(|until| until.since(self.clock.now()));
        let until =
            until.map(|left| Duration::from_nanos(left.as_hns().max(0).cast_unsigned() * 100));
        Some(until.map_or(wait, |left| left.min(wait)))
    }

    /// The place of the run of `game`.
    fn run_of(&self, game: &GameId) -> Option<usize> {
        self.runs.iter().position(|run| run.game() == game)
    }

    /// The place of the run that holds the capture.
    fn holder(&self) -> Option<usize> {
        self.front.holder().and_then(|game| self.run_of(game))
    }

    /// The recording that runs, which is the holder's.
    fn recording_id(&self) -> Option<RecordingId> {
        self.runs.iter().find_map(|run| run.session.recording_id())
    }

    /// The run that holds the capture, as a test reads it.
    #[cfg(test)]
    fn holder_run(&self) -> &Run {
        self.holder().and_then(|at| self.runs.get(at)).expect("a run holds the capture")
    }

    /// The run that holds the capture, as a test changes it.
    #[cfg(test)]
    fn holder_run_mut(&mut self) -> &mut Run {
        let at = self.holder().expect("a run holds the capture");
        &mut self.runs[at]
    }

    /// Takes `message`, now or when it need not wait any more ([`late`]).
    fn arrive(&mut self, message: ControlMessage) {
        if let Some(message) = late::must_wait(self, message) {
            self.handle(message);
        }
    }

    fn handle(&mut self, message: ControlMessage) {
        match message {
            ControlMessage::Late(message, hold) => late::take(self, *message, hold.at()),
            ControlMessage::Settings
            | ControlMessage::Addons
            | ControlMessage::Colour
            | ControlMessage::Shutdown => {}
            ControlMessage::Cut => cuts::follow(self),
            ControlMessage::Command(command) => self.command(&command),
            ControlMessage::Gsi(game, said, at) => clips::gsi_said(self, &game, *said, at),
            ControlMessage::Poll(update, at) => polls::update(self, &update, at),
            ControlMessage::Stats(update, arrival) => stats::update(self, *update, arrival),
            ControlMessage::Log(update, arrival) => log_tail::update(self, *update, arrival),
            ControlMessage::Report(update, number, arrival) => {
                report::arrived(self, *update, number, arrival);
            }
            ControlMessage::Detected(game, event) => clips::detected(self, &game, event),
            ControlMessage::Counted(game, counts, form) => {
                clips::counted(self, &game, (counts, &form));
            }
            ControlMessage::Disk(report) => clips::disk_report(self, report),
            ControlMessage::Recording { run, outcome } => {
                effects::recording_ended(self, run, outcome);
            }
            ControlMessage::PicturesEnded { run, at } => effects::pictures_ended(self, run, at),
            ControlMessage::MicLevel(level) => {
                if self.mic_meter.is_running() {
                    (self.sink)(PipelineEvent::MicLevel(level));
                }
            }
        }
    }

    fn command(&mut self, command: &PipelineCommand) {
        let what = command.label();
        let result = match command {
            PipelineCommand::SaveClip { length, at } => cuts::save_manual(self, *length, *at),
            PipelineCommand::ToggleReplayBuffer => self.toggle(Input::ToggleBuffer, what),
            PipelineCommand::StartRecording { at } => match self.recording_id() {
                Some(_) => Ok(()),
                None => self.toggle(Input::ToggleRecording { at: *at }, what),
            },
            PipelineCommand::StopRecording { id, at } => {
                if self.recording_id() == Some(*id) {
                    addons::user_stops(self, *at);
                    self.toggle(Input::ToggleRecording { at: *at }, what)
                } else {
                    tracing::info!("the recording to stop is over already");
                    Ok(())
                }
            }
            PipelineCommand::ToggleRecording { at } => {
                if addons::user_takes_over(self) {
                    Ok(())
                } else {
                    addons::freeze(self, *at);
                    self.toggle(Input::ToggleRecording { at: *at }, what)
                }
            }
            PipelineCommand::Bookmark { at } => clips::bookmark(self, *at, None),
            PipelineCommand::RememberedGames(remembered) => {
                games::take_remembered(self, remembered);
                Ok(())
            }
            PipelineCommand::MeterMicrophone { device } => meter::request(self, device.clone()),
        };
        if let Err(reason) = result {
            self.fail(what, reason);
        }
        let now = self.clock.now();
        ticks::publish_status(self, now, false);
    }

    /// A toggle of the holder's session (module doc, Commands).
    fn toggle(&mut self, input: Input, what: &'static str) -> Result<(), String> {
        let at = self.holder().ok_or_else(session::no_game)?;
        effects::apply_input(self, at, input, what)
    }

    /// Reports a failure to the user.
    fn fail(&self, what: &str, reason: String) {
        tracing::warn!("{what} failed: {reason}");
        (self.sink)(PipelineEvent::CommandFailed { what: what.to_owned(), reason });
    }

    fn take_settings(&mut self) {
        let next = self.shared.settings.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(new) = next {
            settings::apply(self, &new);
        }
    }

    fn take_input(&mut self) {
        let next = self.shared.input.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(InputHandOver(input)) = next {
            tracing::info!(
                "the input log {}",
                if input.is_some() { "was handed over" } else { "was taken away" }
            );
            self.input = input;
        }
    }

    /// The input log's reader while a file of a session on `recording` gets an input track:
    /// the recorder handed a log over and the game records input (`crate::clips::input`, When
    /// there is none).
    fn input_for(&self, recording: &RecordingSettings) -> Option<&LogReader> {
        self.input.as_ref().filter(|_| recording.input)
    }

    /// The wall time of the engine's time `at`, by both clocks now.
    fn wall_at(&self, at: Timestamp) -> bsp_model::time::WallTime {
        let ago = self.clock.now().since(at).as_millis();
        let wall = self.clock.wall_now().as_unix_millis().saturating_sub(ago);
        bsp_model::time::WallTime::from_unix_millis(wall)
    }

    /// The wall clock on the local calendar.
    fn local_now(&self) -> bsp_model::time::WallTime {
        self.clock.wall_now().with_offset_minutes(platform::utc_offset_minutes())
    }

    /// The sidecar draft of a new file of `game` on its run's `settings`, without a title and
    /// facets: the bitrate of the settings for an own bitrate, else measured (a preset's follows
    /// the picture), and the kinds the game declares, which describe the file's markers.
    fn draft(&self, game: &GameId, settings: &Settings, kind: ClipKind) -> Draft {
        let bitrate = match settings.recording.rate_control {
            RateControl::Bitrate(rate) => Some(rate),
            RateControl::Preset(_) | RateControl::Quality(_) => None,
        };
        let moment = (self.clock.now(), self.clock.wall_now());
        Draft {
            id: ClipId::new(&self.clock),
            game: game.clone(),
            game_name: self.catalog.name_of(game).to_owned(),
            kind,
            created: moment.1,
            moment,
            bitrate,
            title: None,
            facets: Vec::new(),
            known: Ext::new(),
            events: self.scope.integration(game).map_or(&[], |game| game.events),
        }
    }

    /// Ends every run, finishes a running recording and the queued clips, and takes their
    /// reports until the last one of each thread: every recording writer reports its outcome,
    /// the disk thread its end, also after a panic (`crate::recording`, `crate::clips::disk`). A
    /// disk thread whose drive hangs is left behind (`crate::clips::disk`, A drive that hangs).
    fn shutdown(mut self, receiver: &Receiver<ControlMessage>) {
        for run in &self.runs {
            tracing::info!("stopping the session of {}", run.game().as_str());
        }
        late::end(&mut self);
        effects::end_runs(&mut self);
        self.polls.stop();
        self.stats.stop();
        self.log.stop();
        self.disk.close();
        while !self.finishing.is_empty() || !self.disk.has_ended() {
            match receiver.recv_timeout(self.patience) {
                Ok(ControlMessage::Disk(report)) => clips::disk_report(&mut self, report),
                Ok(ControlMessage::Recording { run, outcome }) => {
                    effects::recording_ended(&mut self, run, outcome);
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    if self.disk.stands_still() && self.finishing.is_empty() {
                        tracing::error!("a drive hangs: the clip in work is left to finish later");
                        self.disk.leave();
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.gsi.stop();
        self.payloads.stop();
        let now = self.clock.now();
        ticks::publish_status(&mut self, now, false);
        let Self { disk, .. } = self;
        disk.join();
    }
}

fn scan_wait() -> Duration {
    let hns = u64::try_from(bsp_capture::SCAN_INTERVAL.as_hns()).unwrap_or(15_000_000);
    Duration::from_nanos(hns.saturating_mul(100))
}
