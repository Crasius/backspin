//! Sleep, resume and session lock: while the user is away the pipeline does not run, and it
//! comes back on its own when they return (PL-09).
//!
//! - **Events.** Windows tells the recorder's hidden top-level window (`crate::platform`,
//!   window): `WM_POWERBROADCAST` with `PBT_APMSUSPEND` (sleep or hibernation is about to start)
//!   and `PBT_APMRESUMEAUTOMATIC` ("sent every time the system resumes" \[docs\];
//!   `PBT_APMRESUMESUSPEND` follows it only after user input and is not needed), and, after
//!   `WTSRegisterSessionNotification`, `WM_WTSSESSION_CHANGE` with the session's lock, unlock,
//!   disconnect and connect. Window messages only: no hook (rule `anticheat`, AC-03).
//! - **Away** ([`Presence`]) is asleep, locked or disconnected; the user is back when none of
//!   them holds. Going away shuts the pipeline down, which finishes a running recording and drops
//!   the replay buffer, so nothing from the lock screen, another user's session or the minutes
//!   around a sleep enters the buffer, and a sleep that never ends leaves a finished file. Coming
//!   back starts the pipeline as at the recorder's start; the engine finds the game at its next
//!   scan. A resume without a suspend before it (the pipeline ran through the sleep) restarts the
//!   pipeline, so a GPU or audio device that changed under it is opened again.
//! - **Bounds** (our own). A start that fails after the user came back is tried again every
//!   [`RETRY_EVERY`], [`RETRIES`] times (the GPU may need a moment after a resume); then it stays
//!   failed as any start does, until the next settings reload. A recording that ran when the user
//!   left starts again for the same game once it is back, within [`RECORDING_WAIT`]; later it
//!   is left off, since an old intent should not start a recording by surprise. The same game means
//!   the process that ran: one that was started meanwhile is another run. Only a recording of the
//!   user's own: an add-on's ended with its order, and the add-on orders anew.

use bsp_i18n::{Text, text};
use bsp_model::control::{PipelineCommand, PipelineStatus};
use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, Timestamp};
use tracing::{debug, info, warn};

use super::ControlLoop;

/// Between two starts after the user came back: our own.
pub const RETRY_EVERY: TimeSpan = TimeSpan::from_secs(2);
/// Starts tried again after the first one failed: our own, so the pipeline is back or failed
/// within 10 s of the user's return.
pub const RETRIES: u32 = 5;
/// How long a recording waits for its game after the user came back: our own.
pub const RECORDING_WAIT: TimeSpan = TimeSpan::from_secs(30);

/// A change Windows reports to the recorder's window (module doc, Events).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceEvent {
    /// The computer goes to sleep or hibernates.
    Suspend,
    /// The computer woke up.
    Resume,
    Lock,
    Unlock,
    /// The session left the screen: another user's session took the console, or a remote
    /// session ended.
    Disconnect,
    /// The session is on a screen again, locally or remotely.
    Connect,
}

impl PresenceEvent {
    /// The words of the log line.
    pub fn label(self) -> &'static str {
        match self {
            Self::Suspend => "the computer goes to sleep",
            Self::Resume => "the computer woke up",
            Self::Lock => "Windows was locked",
            Self::Unlock => "Windows was unlocked",
            Self::Disconnect => "the session left the screen",
            Self::Connect => "the session is on a screen again",
        }
    }
}

/// What the pipeline does after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// Shut it down.
    Away,
    /// Start it.
    Back,
    /// Shut it down and start it again (module doc, a resume without a suspend).
    Restart,
}

/// The user's presence and what waits for their return (module doc).
#[derive(Debug, Default)]
pub(super) struct Presence {
    asleep: bool,
    locked: bool,
    disconnected: bool,
    /// The game a recording ran for when the user left, and its process; with the deadline once they
    /// are back.
    recording: Option<(GameId, Option<u32>, Option<Timestamp>)>,
    /// The next start after a failed one, and the starts left.
    retry: Option<(Timestamp, u32)>,
}

impl Presence {
    pub(super) fn away(&self) -> bool {
        self.asleep || self.locked || self.disconnected
    }

    /// Why the pipeline does not run while away: the whole answer to a command.
    pub(super) fn reason(&self) -> Option<Text> {
        if self.asleep {
            Some(text!("paused.asleep"))
        } else if self.locked {
            Some(text!("paused.locked"))
        } else if self.disconnected {
            Some(text!("paused.off_screen"))
        } else {
            None
        }
    }

    /// Takes `event`; `state` is the pipeline's last state with the game's process, which a
    /// recording to resume is read from when the user leaves.
    pub(super) fn apply(
        &mut self,
        event: PresenceEvent,
        (state, pid): (&RecorderState, Option<u32>),
    ) -> Option<Turn> {
        let was_away = self.away();
        let unseen_sleep = event == PresenceEvent::Resume && !self.asleep;
        match event {
            PresenceEvent::Suspend => self.asleep = true,
            PresenceEvent::Resume => self.asleep = false,
            PresenceEvent::Lock => self.locked = true,
            PresenceEvent::Unlock => self.locked = false,
            PresenceEvent::Disconnect => self.disconnected = true,
            PresenceEvent::Connect => self.disconnected = false,
        }
        let turn = match (was_away, self.away()) {
            (false, true) => Turn::Away,
            (true, false) => Turn::Back,
            (false, false) if unseen_sleep => Turn::Restart,
            _ => return None,
        };
        if matches!(turn, Turn::Away | Turn::Restart)
            && let RecorderState::Recording { game, .. } = state
        {
            self.recording = Some((game.clone(), pid, None));
        }
        if turn == Turn::Away {
            self.retry = None;
        }
        Some(turn)
    }

    /// The pipeline started (`started`) or did not, after the user came back or at a try at
    /// `now`: starts the recording's wait, or schedules the next try while tries are left
    /// (module doc, Bounds). `false` when the start failed and no try is left.
    pub(super) fn after_start(&mut self, started: bool, now: Timestamp) -> bool {
        if started {
            self.retry = None;
            if let Some((_, _, deadline)) = self.recording.as_mut() {
                *deadline = Some(now + RECORDING_WAIT);
            }
            return true;
        }
        let left = self.retry.map_or(RETRIES, |(_, left)| left);
        self.retry = left.checked_sub(1).map(|left| (now + RETRY_EVERY, left));
        self.retry.is_some()
    }

    /// When the control thread must wake for the next try; `None` without one or while away.
    pub(super) fn next_retry(&self) -> Option<Timestamp> {
        self.retry.filter(|_| !self.away()).map(|(at, _)| at)
    }

    /// Whether to start the recording again now that the pipeline reports `state` of the process
    /// `pid` at `now` (module doc, Bounds). Once decided either way, the recording is forgotten: started, found
    /// running, or past its wait.
    pub(super) fn recording_due(
        &mut self,
        (state, pid): (&RecorderState, Option<u32>),
        now: Timestamp,
    ) -> bool {
        let Some((game, process, Some(deadline))) = &self.recording else { return false };
        let (due, settled) = match state {
            _ if now > *deadline => (false, true),
            RecorderState::Idle { game: running } | RecorderState::Buffering { game: running } => {
                (running == game && pid == *process, running == game)
            }
            RecorderState::Recording { .. } => (false, true),
            RecorderState::WaitingForGame => (false, false),
        };
        if settled {
            self.recording = None;
        }
        due
    }
}

/// The control thread takes `event` (module doc, Away): the pipeline stops, starts or both.
pub(super) fn on_event(control: &mut ControlLoop, event: PresenceEvent) {
    // As it is now: whose recording runs may have changed since the last report.
    let status = control.pipeline.as_ref().map(|pipeline| pipeline.status());
    let pid = status.as_ref().and_then(|status| status.game_pid);
    let state = status.map_or_else(|| control.report.state().clone(), users_state);
    let Some(turn) = control.presence.apply(event, (&state, pid)) else {
        debug!("{}: the pipeline stays as it is", event.label());
        return;
    };
    if matches!(turn, Turn::Away | Turn::Restart) {
        if let Some(pipeline) = control.pipeline.take() {
            info!("{}: stopping the recording pipeline", event.label());
            pipeline.shutdown();
        }
        control.report.clear_status();
        // A start that failed before is tried again on the return.
        control.report.failure = None;
    }
    control.report.paused = control.presence.reason();
    if matches!(turn, Turn::Back | Turn::Restart) {
        info!("{}: starting the recording pipeline", event.label());
        start(control);
    }
    control.refresh_status(true);
}

/// The state with nothing but the user's own recording in it.
fn users_state(status: PipelineStatus) -> RecorderState {
    match status.state {
        RecorderState::Recording { game, .. } if status.is_recording_lent => {
            RecorderState::Buffering { game }
        }
        state => state,
    }
}

/// The next start after a failed one, when it is due (module doc, Bounds).
pub(super) fn retry_start(control: &mut ControlLoop) {
    let due = control.presence.next_retry().is_some_and(|at| control.clock.now() >= at);
    if due && control.pipeline.is_none() {
        start(control);
        control.refresh_status(true);
    }
}

/// Starts the recording again once the pipeline reports its game (module doc, Bounds).
pub(super) fn resume_recording(control: &mut ControlLoop, status: &PipelineStatus) {
    let now = control.clock.now();
    if control.presence.recording_due((&status.state, status.game_pid), now) {
        info!("the recording starts again: the user and the game are back");
        control.run_command(PipelineCommand::StartRecording { at: now }, None);
    }
}

fn start(control: &mut ControlLoop) {
    control.start_pipeline();
    let started = control.pipeline.is_some();
    if !control.presence.after_start(started, control.clock.now()) {
        warn!("the recording pipeline did not start again; the next settings reload tries again");
    }
}

#[cfg(test)]
#[path = "presence_tests.rs"]
mod tests;
