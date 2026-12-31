//! [`Engine`], the recording pipeline behind [`Pipeline`]: every call puts a message on the
//! control channel (or reads what the control thread published) and returns at once.
//!
//! - **Settings** go to a latest-value slot and wake the control thread, so they are never lost
//!   to a full channel and a burst of reloads applies only the newest.
//! - **Commands** that find the channel full fail at once with `CommandFailed`.
//! - **`status`** copies what the control thread published at its last tick or change.
//! - **`gpus`** answers from what the cards' encoders said before and asks only a card with a new
//!   driver (`crate::devices`), on the caller's thread.
//! - **The input log** ([`Engine::set_input`]) goes to a latest-value slot like the settings.
//!   It is not part of [`Pipeline`]: `bsp-model` cannot name `bsp-input`, which builds on it.
//! - **`shutdown`** waits for the control thread, which finishes a running recording and the
//!   queued clips first, ten seconds at most: a drive may hang. The next engine hears of what is
//!   left ([`Kept::writes`]); the program waits for it at its end ([`Writes::finish`]).

use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, PoisonError};
use std::thread::JoinHandle;

use bsp_i18n::t;
use bsp_input::LogReader;
use bsp_integration::{Game, GameCode};
use bsp_model::control::codec_test::TestedGpu;
use bsp_model::control::{
    DeviceInfo, ListGpus, Pipeline, PipelineCommand, PipelineEvent, PipelineSink, PipelineStatus,
};
#[cfg(test)]
use bsp_model::game::GameId;
use bsp_model::settings::Settings;
use bsp_model::time::Clock;
use bsp_store::AppPaths;

use crate::clips::disk::writes::Writes;
use crate::clock::SharedClock;
use crate::control::{
    self, AddonDoor, CONTROL_MESSAGES, ControlMessage, ControlStart, InputHandOver, RunBook, Scope,
    Shared, TellHost,
};
use crate::devices::Devices;

/// Why the engine did not start.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("{}", t!("session.threads", error = .0.to_string()))]
    Thread(#[from] std::io::Error),
}

/// Gives the code of a game: where the engine's sources ask what a payload, a round or a line
/// means (`bsp_integration::GameCode`). In the recorder it runs in the game's add-on, in a test
/// here.
pub type GameCodes = Arc<dyn Fn(&'static Game) -> Arc<dyn GameCode> + Send + Sync>;

/// The way to the add-on host: the games' code there, and what the engine tells it.
#[derive(Clone)]
pub struct HostSide {
    pub codes: GameCodes,
    pub tell: TellHost,
    pub kept: Kept,
}

/// What whoever starts engines keeps through all of them, one after the other (after a lock).
#[derive(Clone, Default)]
pub struct Kept {
    /// A game that runs on keeps its run.
    pub runs: RunBook,
    /// A clip or a recording that a drive holds up longer than an engine lasts is still announced.
    pub writes: Writes,
}

/// The recording pipeline (crate doc).
pub struct Engine {
    sender: SyncSender<ControlMessage>,
    shared: Arc<Shared>,
    sink: Arc<PipelineSink>,
    door: AddonDoor,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts the control thread, and the disk thread with the first engine. `paths` are the data folders (the settings' clips
    /// folder is applied with each `apply_settings`), `clock` the QPC clock every stamp comes
    /// from, `sink` where events go, `host` the way to the add-ons. Nothing is captured before the
    /// first `apply_settings`.
    pub fn start(
        paths: AppPaths,
        clock: Arc<dyn Clock>,
        sink: PipelineSink,
        host: HostSide,
    ) -> Result<Self, EngineError> {
        Self::start_in(paths, clock, sink, (Scope::default(), host))
    }

    /// An engine that sees only `scope`: the processes a test started and the test's own games
    /// (`crate::control::Scope`), so a game the user runs beside the test is never recorded.
    #[cfg(test)]
    pub(crate) fn start_scoped(
        paths: AppPaths,
        clock: Arc<dyn Clock>,
        sink: PipelineSink,
        scope: Scope,
    ) -> Result<Self, EngineError> {
        Self::start_in(paths, clock, sink, (scope, crate::test_kinds::no_host()))
    }

    /// Hands the engine the reader of the recorder's input log (`bsp_input::InputLog`), or
    /// `None` when there is none any more. From the control thread's next wake, every clip and
    /// every long recording that starts in a session whose game records input
    /// (`recording.input`) gets its input track `<stem>.bspinput` from this log
    /// (`crate::clips::input`). Without a reader no file gets one.
    ///
    /// The log's origin must not be later than the first frame of a file that reads it; a log
    /// that covers the replay buffer and began with the recorder does that.
    pub fn set_input(&self, reader: Option<LogReader>) {
        *self.shared.input.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(InputHandOver(reader));
        // A full channel wakes the control thread soon anyway, and it reads the slot each wake.
        let _woken = self.sender.try_send(ControlMessage::Settings);
    }

    /// Where the add-on host's messages go in.
    pub fn door(&self) -> AddonDoor {
        self.door.clone()
    }

    /// Hands the control thread `event` as the detector of a run of `game` sends it, for an e2e
    /// test's auto clip; `false` when the channel is full.
    #[cfg(test)]
    pub(crate) fn detected(&self, game: &GameId, event: bsp_model::event::Event) -> bool {
        self.sender.try_send(ControlMessage::Detected(game.clone(), event)).is_ok()
    }

    /// The games of the runs, the holder's first, as the control thread last published them:
    /// what an e2e test checks before it trusts a switch.
    #[cfg(test)]
    pub(crate) fn running(&self) -> Vec<GameId> {
        let status = self.shared.status.lock().unwrap_or_else(PoisonError::into_inner);
        status.running.iter().map(|run| run.game.clone()).collect()
    }

    /// Blocks until the control thread publishes a status that meets `wanted`, woken by each
    /// publish (a test seam: the e2e tests wait on the control thread, not on a clock). `wanted`
    /// runs under the status lock and must not ask the engine.
    #[cfg(test)]
    pub(crate) fn await_status(
        &self,
        mut wanted: impl FnMut(&PipelineStatus) -> bool,
    ) -> PipelineStatus {
        let status = self.shared.status.lock().unwrap_or_else(PoisonError::into_inner);
        self.shared
            .published
            .wait_while(status, |status| !wanted(status))
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn start_in(
        paths: AppPaths,
        clock: Arc<dyn Clock>,
        sink: PipelineSink,
        (scope, host): (Scope, HostSide),
    ) -> Result<Self, EngineError> {
        let (sender, receiver) = mpsc::sync_channel(CONTROL_MESSAGES);
        let shared = Arc::new(Shared::new(Devices::kept_in(paths.encoders_file())));
        let sink = Arc::new(sink);
        let events = Arc::clone(&sink);
        let clock = SharedClock::new(clock);
        let door = AddonDoor {
            shared: Arc::clone(&shared),
            sender: sender.clone(),
            clock: clock.clone(),
            tell: Arc::clone(&host.tell),
        };
        let thread = control::spawn(ControlStart {
            paths,
            clock,
            sink: Box::new(move |event| events(event)),
            shared: Arc::clone(&shared),
            sender: sender.clone(),
            receiver,
            scope,
            host,
        })?;
        Ok(Self { sender, shared, sink, door, thread: Some(thread) })
    }
}

impl Pipeline for Engine {
    fn apply_settings(&mut self, settings: &Settings) {
        *self.shared.settings.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(settings.clone());
        // A full channel wakes the control thread soon anyway, and it reads the slot each wake.
        let _woken = self.sender.try_send(ControlMessage::Settings);
    }

    fn command(&mut self, command: PipelineCommand) {
        let what = command.label().to_owned();
        match self.sender.try_send(ControlMessage::Command(command)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                let reason = t!("session.busy").to_owned();
                (self.sink)(PipelineEvent::CommandFailed { what, reason });
            }
            Err(TrySendError::Disconnected(_)) => {
                let reason = t!("session.stopped").to_owned();
                (self.sink)(PipelineEvent::CommandFailed { what, reason });
            }
        }
    }

    fn status(&self) -> PipelineStatus {
        self.shared.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn audio_devices(&self) -> Vec<DeviceInfo> {
        crate::devices::audio()
    }

    fn gpus(&self) -> ListGpus {
        let shared = Arc::clone(&self.shared);
        Box::new(move || shared.devices.gpus())
    }

    fn set_tested_gpus(&mut self, tested: &[TestedGpu]) {
        self.shared.devices.set_tested(tested);
    }

    fn shutdown(self: Box<Self>) {
        drop(self);
    }
}

/// An engine dropped without `shutdown` stops the same way.
impl Drop for Engine {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        // A closed channel means the control thread has already ended.
        let _ended = self.sender.send(ControlMessage::Shutdown);
        if thread.join().is_err() {
            tracing::error!("the control thread panicked");
        }
    }
}
