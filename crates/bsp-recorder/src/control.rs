//! The control thread: the one owner of the pipeline, the settings and the last status.
//!
//! It sleeps on the [`ControlQueue`] and handles one message at a time:
//! - App commands (`bsp_ipc::Command`): recording commands go to the pipeline with the moment the
//!   command arrived; `QueryStatus` and `ListAudioDevices` are answered to the asking app;
//!   `ListGpus` starts a listing of the graphics cards on a thread of its own (submodule `cards`);
//!   `ReloadSettings` reads `settings.json` again ([`bsp_store::settings_file::load`]) and
//!   applies it (the games' push integrations included: they follow the settings only) and
//!   starts the background add-ons that are switched on;
//!   `ListDetectedGames` is answered with the detected games, `AddGame` adds a game by its
//!   program file and `SetGameRecording` switches a remembered game on or off as the tray does
//!   (submodule `games`); `ListRunningPrograms` starts a listing of the programs
//!   that draw with the GPU on a thread of its own, whose list the asking apps get
//!   (`RunningPrograms` below; submodule `programs`);
//!   `ListIntegrations` is answered with the pipeline's last
//!   integration status (while the pipeline has sent none yet, its first list follows as a
//!   broadcast); `MeterMicrophone` goes to the pipeline, which holds the microphone meter for its
//!   lease; `Shutdown` ends the loop.
//! - Hotkey presses and tray choices, with the moment of the press (rule `testing`,
//!   `clip_window_uses_event_time_not_save_time`); "Save short clip" carries the short clip
//!   length of the game that runs, its own where the user set one; "Don't record `<name>`"
//!   switches the detected
//!   game that records off, "Record `<name>`" the switched-off game that runs back on.
//! - The add-ons that the host put back after the PC went down in an installation
//!   ([`ControlMsg::AddonsBack`]) are read again, as with `ReloadSettings`.
//! - Pipeline events: `ClipSaved` plays the clip sound and goes to every app, `CommandFailed`
//!   goes to every app, `StatusChanged` reads the status and sends it to every app,
//!   `GameRemembered` updates `games.json` (submodule `games`, the file's only writer),
//!   `IntegrationsChanged` is kept and goes to every app (`Notice::Integrations`; the pipeline
//!   sends it on a change only, at most once a second), `MicLevel` goes to every app
//!   (`Notice::MicLevel`, at most 20 a second while the meter runs).
//! - The codec test's steps from the `bsp-codecs` thread, which runs once per graphics card and
//!   driver while no game does, and when an app asks (`TestCodecs`; submodule `codecs`).
//! - The running programs from the `bsp-programs` thread (`ControlMsg::RunningPrograms`): to
//!   every app that asked since the listing started, the thread joined.
//! - Sleep, resume, lock and unlock from the window thread: the pipeline shuts down while the
//!   user is away and starts again when they are back, a recording included (submodule
//!   `presence`).
//!
//! Recorded input: the control thread tells the window thread what the running
//! session records of the input ([`Desktop::record_input`]): the game's `recording.input` and
//! capture set while the pipeline buffers or records for it, nothing in every other state. It
//! follows the settings in force at each status refresh, as the engine reads them when it
//! writes a file, so switching "Record input" off stops the capture at once. The input log's
//! reader goes to the pipeline with each start ([`PipelineStart::input`]). The log is made
//! once, for the longest replay buffer the settings held at the recorder's start; settings
//! that ask for a longer one afterwards are named in the log file ([`input_log_covers`]).
//!
//! Keyboards with analog keys (`crate::input::analog`): the `bsp-analog` thread sends its list
//! whenever it changed ([`ControlMsg::AnalogKeyboards`]); the control thread keeps the last one
//! and sends it to every app (`Notice::AnalogKeyboards`). `ListAnalogKeyboards` is answered
//! with the kept list and makes the thread look again ([`Desktop::find_keyboards`]), as does
//! the window's news that a device came or went; while no list has come yet, the first one
//! follows as a broadcast.
//!
//! The status every app and the tray see is the pipeline's, merged with what only the recorder
//! knows (submodule `status`): hotkeys another program owns
//! ([`HealthIssue::HotkeyTaken`](bsp_model::stats::HealthIssue::HotkeyTaken)) and a pipeline that
//! did not start. A start failure does not end the process: the tray shows the reason, every
//! recording command answers with it, and the next settings reload tries the start again, so
//! the user can fix the setting from the app.
//!
//! Waking: while no game runs the loop waits without a timeout and wakes only on messages; while
//! one runs it also wakes once per [`STATUS_INTERVAL`] to send the status ([`next_wait`]), and
//! after a failed start on the user's return it wakes for the next try. The
//! desktop side (tray, hotkeys, `EcoQoS`, autostart, clip sound) sits behind [`Desktop`], so the
//! tests drive this loop without a window.

use std::sync::Arc;
use std::time::Duration;

use backspin_contract::link::ToHost;
use bsp_i18n::{Language, t};
use bsp_input::{Capture, LogReader};
use bsp_ipc::{ClientId, Command, Notice, NoticeSender};
use bsp_model::clip::ClipKind;
use bsp_model::control::codec_test::TestedGpu;
use bsp_model::control::{AnalogKeyboard, Pipeline, PipelineCommand, PipelineEvent, PipelineSink};
use bsp_model::game::{DetectedGame, GameIntegration};
use bsp_model::ids::RecordingId;
use bsp_model::settings::{HotkeyAction, HotkeySettings, RecordingSettings, Settings};
use bsp_model::stats::RecorderState;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_store::AppPaths;
use bsp_store::json_file::LoadNote;
use bsp_store::settings_file;
use tracing::{debug, error, info, warn};

use crate::beside;
use crate::host::HostLink;
use crate::queue::{ControlMsg, ControlQueue};
use crate::tray::{Balloon, TrayView};

mod cards;
pub mod codecs;
mod games;
mod presence;
mod programs;
mod status;

pub use codecs::CodecStep;
use codecs::check::TestCodecs;
use presence::Presence;
pub use presence::PresenceEvent;
pub use programs::ListPrograms;
use status::Report;
pub use status::{STATUS_INTERVAL, next_wait, status_interval};

/// The recorder's version in every status notice; the app restarts a recorder of another one.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the pipeline gets when it starts.
pub struct PipelineStart<'a> {
    pub settings: &'a Settings,
    /// The data folders with the settings' clips folder applied.
    pub paths: &'a AppPaths,
    pub clock: &'a Arc<dyn Clock>,
    /// Where the pipeline reports its events; it only pushes to the control queue.
    pub sink: PipelineSink,
    /// The reader of the input log the window thread writes; `None` when the recorder
    /// keeps no input (no window thread). The pipeline writes the input tracks from it.
    pub input: Option<LogReader>,
    /// The line to the add-ons, whose code reads the games; `None` when it did not start.
    pub host: Option<&'a HostLink>,
}

/// Starts the pipeline: at the start of the loop, and again on a settings reload while the last
/// start failed. `Err` carries the reason in plain English for the tray and the app.
pub type StartPipeline =
    Box<dyn FnMut(PipelineStart<'_>) -> Result<Box<dyn Pipeline>, String> + Send>;

/// What the control thread changes on the desktop; the window thread and Windows in the
/// recorder, a fake in tests.
pub trait Desktop: Send {
    fn show_tray(&mut self, view: &TrayView);
    /// A line of an add-on at the tray icon (`crate::tray::added`).
    fn show_balloon(&mut self, balloon: Balloon);
    fn bind_hotkeys(&mut self, hotkeys: &HotkeySettings);
    /// The process of the game the pipeline runs for changed (`None`: no game runs); the game
    /// hotkeys act only while it is in front.
    fn follow_game(&mut self, pid: Option<u32>);
    /// What the running session records of the input changed (module doc, Recorded input);
    /// `Capture::OFF` while no session records input.
    fn record_input(&mut self, capture: Capture);
    /// Look for keyboards with analog keys again (module doc); the list comes back as
    /// [`ControlMsg::AnalogKeyboards`].
    fn find_keyboards(&mut self);
    fn set_efficiency_mode(&mut self, on: bool);
    fn set_autostart(&mut self, on: bool);
    fn play_clip_sound(&mut self);
    /// An add-on may have been switched on or off, or replaced: the games are read anew from the
    /// packages (`bsp_games::load`), the tray menu has the entries of those that are on, and the
    /// add-on host runs if one of them works in the background (`crate::host`). Gives the games whose
    /// new rules do not count, each with the reason. Called on every settings reload.
    fn load_addons(&mut self) -> Vec<(&'static str, String)>;
}

/// Everything the control loop owns.
pub struct ControlSetup {
    pub paths: AppPaths,
    pub clock: Arc<dyn Clock>,
    /// The settings loaded at start.
    pub settings: Settings,
    /// Windows' own language, for settings that follow it (`bsp_i18n::system_language`).
    pub system: &'static Language,
    /// The detected games loaded from `games.json` at start (submodule `games`).
    pub detected: Vec<DetectedGame>,
    pub queue: ControlQueue,
    /// The IPC server's notices; `None` when the server did not start.
    pub notices: Option<NoticeSender>,
    pub desktop: Box<dyn Desktop>,
    pub start: StartPipeline,
    /// The reader of the input log the desktop's window thread writes; `None` without one.
    pub input: Option<LogReader>,
    /// The line to the add-ons (`crate::host`).
    pub host: Option<HostLink>,
    /// Lists the programs that draw with the GPU now (submodule `programs`).
    pub programs: ListPrograms,
    /// Tries the codecs of a graphics card (submodule `codecs`).
    pub codecs: Arc<dyn TestCodecs>,
    /// What the codec tests before this start found ([`codecs::load`]).
    pub tested: Vec<TestedGpu>,
}

/// The longest replay buffer `settings` ask for: the all-games value or a game's own.
pub fn longest_replay_buffer(settings: &Settings) -> TimeSpan {
    let own = settings.per_game.games().map(|game| settings.recording_for(game).replay_buffer);
    own.fold(settings.recording.replay_buffer, TimeSpan::max)
}

/// Whether the input log behind `reader` reaches back over the longest replay buffer of
/// `settings` and the lead of a clip's input track (`bsp_input::log::SLACK_SECS`).
pub fn input_log_covers(reader: &LogReader, settings: &Settings) -> bool {
    let slack = TimeSpan::from_secs(i64::from(bsp_input::log::SLACK_SECS));
    reader.span() >= longest_replay_buffer(settings) + slack
}

/// The pipeline command for a hotkey or tray action pressed at `at`.
pub fn action_command(
    action: HotkeyAction,
    recording: &RecordingSettings,
    at: Timestamp,
) -> PipelineCommand {
    match action {
        HotkeyAction::SaveClip => PipelineCommand::SaveClip { length: None, at },
        HotkeyAction::SaveShortClip => {
            PipelineCommand::SaveClip { length: Some(recording.short_clip_length), at }
        }
        HotkeyAction::ToggleReplayBuffer => PipelineCommand::ToggleReplayBuffer,
        HotkeyAction::ToggleRecording => PipelineCommand::ToggleRecording { at },
        HotkeyAction::Bookmark => PipelineCommand::Bookmark { at },
    }
}

/// What the app's switch and the tray's entry mean: start a recording, or `stop` the one they
/// showed. Only the key toggles.
const fn record_command(stop: Option<RecordingId>, at: Timestamp) -> PipelineCommand {
    match stop {
        Some(id) => PipelineCommand::StopRecording { id, at },
        None => PipelineCommand::StartRecording { at },
    }
}

enum Flow {
    Continue,
    Stop,
}

/// The control thread's state; [`ControlLoop::run`] consumes it.
pub struct ControlLoop {
    paths: AppPaths,
    clock: Arc<dyn Clock>,
    settings: Settings,
    system: &'static Language,
    /// The remembered detected games with the user's switches; `games.json` mirrors it.
    detected: Vec<DetectedGame>,
    queue: ControlQueue,
    notices: Option<NoticeSender>,
    desktop: Box<dyn Desktop>,
    start: StartPipeline,
    input: Option<LogReader>,
    host: Option<HostLink>,
    programs: ListPrograms,
    /// The running-programs listing that runs, with the apps that asked.
    listing: programs::Listing,
    /// The listing of the graphics cards that runs, with the apps that asked.
    cards: cards::Cards,
    codecs: codecs::Codecs,
    pipeline: Option<Box<dyn Pipeline>>,
    /// The pipeline's last integration status; `None` until it sent one.
    integrations: Option<Vec<GameIntegration>>,
    /// The `bsp-analog` thread's last list of keyboards; `None` until it sent one.
    keyboards: Option<Vec<AnalogKeyboard>>,
    report: Report,
    presence: Presence,
    drops_reported: u64,
}

impl ControlLoop {
    pub fn new(setup: ControlSetup) -> Self {
        Self {
            paths: setup.paths,
            clock: setup.clock,
            settings: setup.settings,
            system: setup.system,
            detected: setup.detected,
            queue: setup.queue,
            notices: setup.notices,
            desktop: setup.desktop,
            start: setup.start,
            input: setup.input,
            host: setup.host,
            programs: setup.programs,
            listing: programs::Listing::default(),
            cards: cards::Cards::default(),
            codecs: codecs::Codecs::new(setup.codecs, setup.tested),
            pipeline: None,
            integrations: None,
            keyboards: None,
            report: Report::default(),
            presence: Presence::default(),
            drops_reported: 0,
        }
    }

    /// Starts the pipeline, then handles messages until `Shutdown` or Quit, then shuts the
    /// pipeline down, ends the line that heard of its last clips, ends a codec test, joins a listing
    /// of the running programs or the graphics cards and only then lets the desktop go: the window
    /// thread's session end waits for exactly that (`crate::shell`).
    pub fn run(mut self) {
        self.start_pipeline();
        self.desktop.bind_hotkeys(&self.settings.hotkeys);
        self.desktop.set_autostart(self.settings.general.start_with_windows);
        self.refresh_status(true);
        loop {
            let msg = self.queue.recv(self.wait());
            self.report_drops();
            if let Some(msg) = msg
                && matches!(self.handle(msg), Flow::Stop)
            {
                break;
            }
            self.tick();
        }
        if let Some(pipeline) = self.pipeline.take() {
            info!("stopping the recording pipeline");
            pipeline.shutdown();
        }
        if let Some(host) = &self.host {
            host.close();
        }
        self.codecs.shut_down();
        self.listing.join();
        self.cards.join();
        drop(self.desktop);
    }

    fn start_pipeline(&mut self) {
        let paths = self.paths.clone().with_storage(&self.settings.storage);
        let start = PipelineStart {
            settings: &self.settings,
            paths: &paths,
            clock: &self.clock,
            sink: self.queue.pipeline_sink(),
            input: self.input.clone(),
            host: self.host.as_ref(),
        };
        match (self.start)(start) {
            Ok(mut pipeline) => {
                // Before the settings, so the first scan knows the remembered games.
                pipeline.command(PipelineCommand::RememberedGames(self.detected.clone()));
                pipeline.set_tested_gpus(self.codecs.tested());
                pipeline.apply_settings(&self.settings);
                self.pipeline = Some(pipeline);
                self.report.failure = None;
                info!("the recording pipeline started");
            }
            Err(reason) => {
                error!("the recording pipeline did not start: {reason}");
                self.report.failure = Some(reason);
            }
        }
    }

    fn handle(&mut self, msg: ControlMsg) -> Flow {
        match msg {
            ControlMsg::Ipc { client, command, at } => {
                return self.on_command(client, &command, at);
            }
            ControlMsg::Action { action, at, source } => {
                info!("{} ({source:?})", action.text().source());
                let command = action_command(action, &self.recording_in_force(), at);
                self.run_command(command, None);
            }
            ControlMsg::Record { stop, at } => {
                info!("{} recording (Tray)", if stop.is_some() { "stop" } else { "start" });
                self.run_command(record_command(stop, at), None);
            }
            ControlMsg::SetGameRecording { game, record } => {
                let verb = if record { "Record" } else { "Don't record" };
                info!("{verb} {} (Tray)", game.as_str());
                games::set_recording(self, None, &game, record);
            }
            ControlMsg::Added(whose) => {
                info!("`{}` of the add-on {} (Tray)", whose.contribution, whose.addon);
                if let Some(host) = &self.host {
                    host.tell(ToHost::Run(*whose));
                }
            }
            ControlMsg::Said(balloon) => self.desktop.show_balloon(balloon),
            ControlMsg::AddonsBack => self.apply(self.settings.clone()),
            ControlMsg::Quit => {
                info!("quit");
                return Flow::Stop;
            }
            ControlMsg::Pipeline(event) => self.on_pipeline_event(event),
            ControlMsg::HotkeysTaken(taken) => {
                if taken != self.report.taken {
                    self.report.taken = taken;
                    self.refresh_status(true);
                }
            }
            ControlMsg::Presence(event) => presence::on_event(self, event),
            ControlMsg::DevicesChanged => self.desktop.find_keyboards(),
            ControlMsg::AnalogKeyboards(list) => {
                if self.keyboards.as_ref() != Some(&list) {
                    self.broadcast(&Notice::AnalogKeyboards(list.clone()));
                    self.keyboards = Some(list);
                }
            }
            ControlMsg::RunningPrograms(list) => programs::on_listed(self, list),
            ControlMsg::Gpus(gpus) => cards::on_listed(self, gpus),
            ControlMsg::CodecTest(step) => codecs::on_step(self, step),
        }
        Flow::Continue
    }

    /// The recording settings the game that runs is recorded with: its own values where the
    /// user set them (`Settings::recording_for`), the all-games ones while no game runs. The
    /// game is the one of the pipeline's last status.
    fn recording_in_force(&self) -> RecordingSettings {
        match self.report.state().game() {
            Some(game) => self.settings.recording_for(game),
            None => self.settings.recording,
        }
    }

    /// What the running session records of the input (module doc, Recorded input).
    fn input_in_force(&self) -> Capture {
        match self.report.state() {
            RecorderState::Buffering { game } | RecorderState::Recording { game, .. } => {
                Capture::of(&self.settings.recording_for(game))
            }
            RecorderState::WaitingForGame | RecorderState::Idle { .. } => Capture::OFF,
        }
    }

    /// Says once per settings change when the input log is shorter than the replay buffer.
    fn check_input_log(&self) {
        if let Some(reader) = &self.input
            && !input_log_covers(reader, &self.settings)
        {
            warn!(
                "the input log holds {} s and the replay buffer is now {} s: a longer clip gets \
                 its input only for the log's length until the recorder starts again",
                reader.span().as_millis() / 1000,
                longest_replay_buffer(&self.settings).as_millis() / 1000
            );
        }
    }

    /// How long the loop may sleep: until the status broadcast or the next start after a failed
    /// one, whichever comes first (module doc, Waking).
    fn wait(&self) -> Option<Duration> {
        let now = self.clock.now();
        match (self.report.wait(now), next_wait(self.presence.next_retry(), now)) {
            (Some(status), Some(retry)) => Some(status.min(retry)),
            (status, retry) => status.or(retry),
        }
    }

    fn on_command(&mut self, client: ClientId, command: &Command, at: Timestamp) -> Flow {
        let what = command.label();
        match *command {
            Command::SaveClip { length } => {
                self.run_command(PipelineCommand::SaveClip { length, at }, Some(client));
            }
            Command::ToggleReplayBuffer => {
                self.run_command(PipelineCommand::ToggleReplayBuffer, Some(client));
            }
            Command::StartRecording => self.run_command(record_command(None, at), Some(client)),
            Command::StopRecording { id } => {
                self.run_command(record_command(Some(id), at), Some(client));
            }
            Command::Bookmark => self.run_command(PipelineCommand::Bookmark { at }, Some(client)),
            Command::ReloadSettings => {
                if let Some(settings) = self.load_settings(client, what) {
                    info!("settings reloaded");
                    self.apply(settings);
                }
            }
            Command::QueryStatus => {
                self.refresh_status(false);
                self.send(client, &self.report.notice());
            }
            Command::ListAudioDevices => match &self.pipeline {
                Some(pipeline) => {
                    self.send(client, &Notice::AudioDevices(pipeline.audio_devices()));
                }
                None => self.fail(Some(client), what, &self.report.not_running()),
            },
            Command::ListGpus => cards::ask(self, client),
            Command::ListDetectedGames => {
                self.send(client, &Notice::DetectedGames(self.detected.clone()));
            }
            Command::ListIntegrations => match (&self.integrations, &self.pipeline) {
                (Some(list), _) => self.send(client, &Notice::Integrations(list.clone())),
                // The pipeline's first list is on its way and goes to every app.
                (None, Some(_)) => {}
                (None, None) => self.fail(Some(client), what, &self.report.not_running()),
            },
            Command::MeterMicrophone { ref device } => {
                let device = device.clone();
                self.run_command(PipelineCommand::MeterMicrophone { device }, Some(client));
            }
            Command::AddGame { ref path } => games::add_game(self, client, what, path),
            Command::ListRunningPrograms => programs::ask(self, client, what),
            Command::SetGameRecording { ref game, record } => {
                let verb = if record { "Record" } else { "Don't record" };
                info!("{verb} {} (app)", game.as_str());
                games::set_recording(self, Some((client, what)), game, record);
            }
            Command::TestCodecs { ref gpu } => codecs::ask(self, client, gpu.clone()),
            Command::ListAnalogKeyboards => {
                // Without a list yet, the thread's first one is on its way to every app.
                if let Some(list) = &self.keyboards {
                    self.send(client, &Notice::AnalogKeyboards(list.clone()));
                }
                self.desktop.find_keyboards();
            }
            // The line to the host heard of it where it came in (`crate::queue`).
            Command::HostRuns => {}
            Command::Shutdown => {
                info!("shutdown requested by {client}");
                return Flow::Stop;
            }
        }
        Flow::Continue
    }

    fn run_command(&mut self, command: PipelineCommand, client: Option<ClientId>) {
        match &mut self.pipeline {
            Some(pipeline) => pipeline.command(command),
            None => self.fail(client, command.label(), &self.report.not_running()),
        }
    }

    fn on_pipeline_event(&mut self, event: PipelineEvent) {
        match event {
            PipelineEvent::ClipSaved { id, video_path, kind } => {
                info!("{} saved: {}", kind.text().source(), video_path.display());
                // Exports come from the editor, where the user sees them finish.
                if self.settings.general.clip_sound && kind != ClipKind::Export {
                    self.desktop.play_clip_sound();
                }
                self.broadcast(&Notice::ClipSaved { id, video_path });
            }
            PipelineEvent::StatusChanged => self.refresh_status(true),
            PipelineEvent::CommandFailed { what, reason } => self.fail(None, &what, &reason),
            PipelineEvent::GameRemembered(game) => games::on_game_remembered(self, &game),
            PipelineEvent::IntegrationsChanged(list) => {
                self.broadcast(&Notice::Integrations(list.clone()));
                self.integrations = Some(list);
            }
            PipelineEvent::MicLevel(level) => self.broadcast(&Notice::MicLevel(level)),
        }
    }

    /// Reads `settings.json`; `None` (answered to `client`) when it could not be read, in which
    /// case the settings in use stay.
    fn load_settings(&self, client: ClientId, what: &str) -> Option<Settings> {
        let mut loaded = settings_file::load(&self.paths);
        match &loaded.note {
            None => {}
            Some(LoadNote::Unreadable { error, .. }) => {
                let reason = t!("settings.unreadable", error);
                self.fail(Some(client), what, &reason);
                return None;
            }
            Some(LoadNote::Corrupt { backup, error }) => {
                let reason = match backup {
                    None => t!("settings.damaged", error),
                    Some(path) => {
                        t!("settings.damaged_moved", error, path = path.display().to_string())
                    }
                };
                self.fail(None, Command::APPLY_SETTINGS.get(), &reason);
            }
            Some(LoadNote::Repaired { backup, sections }) => {
                warn!(
                    "settings.json: invalid sections {sections:?} use their defaults (copy: {backup:?})"
                );
            }
        }
        beside::keep_apart(&mut loaded.settings);
        Some(loaded.settings)
    }

    fn apply(&mut self, settings: Settings) {
        let hotkeys_changed = settings.hotkeys != self.settings.hotkeys;
        let gpu_changed = settings.general.gpu != self.settings.general.gpu;
        self.settings = settings;
        // Before anything is said: the refresh below then rebuilds the tray in this language.
        bsp_i18n::set_language(self.settings.general.language.over(self.system));
        self.check_input_log();
        if hotkeys_changed {
            self.desktop.bind_hotkeys(&self.settings.hotkeys);
        }
        self.desktop.set_autostart(self.settings.general.start_with_windows);
        for (game, why) in self.desktop.load_addons() {
            self.fail(None, &t!("game.new_rules", game), &t!("game.old_rules", why));
        }
        match &mut self.pipeline {
            Some(pipeline) => pipeline.apply_settings(&self.settings),
            // While the user is away the settings wait for their return.
            None if self.presence.away() => {}
            None => self.start_pipeline(),
        }
        self.refresh_status(true);
        if gpu_changed {
            codecs::look(self);
        }
    }

    /// Brings `EcoQoS`, the tray, the game hotkeys, the recorded input and (with `broadcast`) the
    /// apps up to date with the pipeline's status.
    fn refresh_status(&mut self, broadcast: bool) {
        let status = self.pipeline.as_ref().map(|pipeline| pipeline.status());
        let state = status.as_ref().map(|status| status.state.clone());
        let changes = self.report.refresh(status, &self.settings, &self.detected, self.clock.now());
        if let Some(on) = changes.efficiency {
            self.desktop.set_efficiency_mode(on);
        }
        if let Some(view) = changes.tray {
            self.desktop.show_tray(view);
        }
        if let Some(status::GamePid(pid)) = changes.game {
            self.desktop.follow_game(pid);
        }
        // After the game's process: the window thread needs it to tell the game in front.
        if let Some(capture) = self.report.input_change(self.input_in_force()) {
            self.desktop.record_input(capture);
        }
        // The notice is a copy of the whole status: made only while an app is connected.
        if broadcast && self.notices.as_ref().is_some_and(NoticeSender::is_heard) {
            self.broadcast(&self.report.notice());
        }
        if let Some(state) = state {
            presence::resume_recording(self, &state);
        }
        codecs::follow(self);
    }

    /// Sends the status once a second while a game runs; tries a start that is due.
    fn tick(&mut self) {
        if self.report.take_due(self.clock.now()) {
            self.refresh_status(true);
        }
        presence::retry_start(self);
    }

    /// Reports a failed command to `client`, or to every app when it came from elsewhere.
    fn fail(&self, client: Option<ClientId>, what: &str, reason: &str) {
        warn!("{what} failed: {reason}");
        let notice = Notice::CommandFailed { what: what.to_owned(), reason: reason.to_owned() };
        match client {
            Some(client) => self.send(client, &notice),
            None => self.broadcast(&notice),
        }
    }

    fn send(&self, client: ClientId, notice: &Notice) {
        if let Some(notices) = &self.notices
            && let Err(e) = notices.send(client, notice)
        {
            debug!("no answer to {client}: {e}");
        }
    }

    fn broadcast(&self, notice: &Notice) {
        if let Some(notices) = &self.notices
            && let Err(e) = notices.broadcast(notice)
        {
            warn!("a notice could not be sent: {e}");
        }
    }

    fn report_drops(&mut self) {
        let dropped = self.queue.dropped();
        if dropped > self.drops_reported {
            let lost = dropped - self.drops_reported;
            warn!("{lost} control messages were dropped: the control queue was full");
            self.drops_reported = dropped;
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_input::InputLog;
    use bsp_model::game::GameId;
    use bsp_model::settings::GameField;

    use super::*;

    #[test]
    fn the_input_log_covers_the_longest_replay_buffer_a_game_or_all_games_ask_for() {
        let mut settings = Settings::default();
        let start = Timestamp::from_hns(1);
        let (_writer, reader) = InputLog::start(start, longest_replay_buffer(&settings));
        assert!(input_log_covers(&reader, &settings));
        // One game runs on a five-minute buffer: the log made for two minutes is too short.
        let mut long = Settings::default();
        long.recording.replay_buffer = TimeSpan::from_secs(300);
        settings.per_game.set(&GameId::new("cs2"), GameField::ReplayBuffer, &long);
        assert_eq!(longest_replay_buffer(&settings), TimeSpan::from_secs(300));
        assert!(!input_log_covers(&reader, &settings));
        assert!(!input_log_covers(&reader, &long));
        let (_writer, reader) = InputLog::start(start, longest_replay_buffer(&settings));
        assert!(input_log_covers(&reader, &settings) && input_log_covers(&reader, &long));
    }

    #[test]
    fn hotkey_actions_carry_the_press_time_and_the_short_clip_length() {
        let recording = RecordingSettings::default();
        let at = Timestamp::from_hns(123);
        assert_eq!(
            action_command(HotkeyAction::SaveShortClip, &recording, at),
            PipelineCommand::SaveClip { length: Some(TimeSpan::from_secs(30)), at }
        );
        assert_eq!(
            action_command(HotkeyAction::SaveClip, &recording, at),
            PipelineCommand::SaveClip { length: None, at }
        );
        assert_eq!(
            action_command(HotkeyAction::ToggleRecording, &recording, at),
            PipelineCommand::ToggleRecording { at }
        );
    }
}
