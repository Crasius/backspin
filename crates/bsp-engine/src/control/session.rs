//! The session state machine: what the recorder does for the game of one run (`super::run`),
//! and which pipeline actions each input asks for. A run's session only ever sees its own game.
//! Pure: the control thread carries out the [`Effect`]s, the tests check them.
//!
//! - **Phases.** No game: waiting. A game without the replay buffer: idle, no pipeline. The
//!   replay buffer on: buffering, the pipeline runs. A long recording: recording, the pipeline
//!   runs, with the replay buffer on or off (off: the ring still fills, clips are refused).
//! - **Game seen.** The game seen first starts buffering when `buffer_with_game` is on, else
//!   idle. Seen again with `restart` (a settings change the running buffer cannot take,
//!   `super::settings`), the pipeline stops and starts anew: the replay buffer starts over, a
//!   running recording ends and a new one starts in a new file.
//! - **New target** (the game's new window, process or, for monitor capture, monitor). The
//!   buffer keeps its ring: its stages park and resume on the new target (`Effect::Retarget`,
//!   `super::effects`, Retarget); a running recording ends and a new one starts in a new file.
//! - **Game gone.** A running recording finishes its file, the pipeline stops, and the phase is
//!   waiting again.
//! - **A recording's end.** With the stages it is over once they are ([`Effect::EndRecording`]), so
//!   it gets the last they took in; while they go on it ends where the key was pressed
//!   ([`Effect::StopRecording`]).
//! - **Toggles.** Without a game both toggles fail with "No game is running". The replay buffer
//!   toggles between idle and buffering, or flips the flag of a recording. A recording starts
//!   from idle (which starts the pipeline) or from buffering, and its stop returns to the phase
//!   the buffer flag names. A recording that ends on its own (the disk fell behind) does the same.
//! - **Pipeline failure.** A pipeline that cannot start leaves the game idle; the toggle retries.
//! - **Pending auto clips.** A step that stops the pipeline (the game gone, the buffer
//!   toggled off, a restart, engine stop), ends buffering (the buffer toggled off
//!   during a recording) or ends the game takes away what the trigger policy's pending clips wait
//!   for: their ring, their buffer or their game ([`Session::ends_pending_clips`]). The control
//!   thread cuts them before the step, while the session is still the one they were made in
//!   (`effects`, Pending auto clips first).

use bsp_i18n::t;
use bsp_model::game::GameId;
use bsp_model::ids::RecordingId;
use bsp_model::stats::RecorderState;
use bsp_model::time::Timestamp;

/// What the control thread must do, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    StartPipeline,
    StopPipeline,
    /// The running stages park and resume on the run's new target; the ring stays.
    Retarget,
    StartRecording,
    /// The recording ends here, and the stages go on: a cut in the order of submission.
    StopRecording,
    /// The recording ends with its stages, which the next effect stops or parks (`super::live`,
    /// An end).
    EndRecording,
}

/// An input to the state machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    /// The run's game was seen; `restart` restarts its pipeline (module doc, Game seen).
    GameSeen {
        game: GameId,
        restart: bool,
    },
    /// The run's game has a new capture target (module doc, New target).
    NewTarget,
    GameGone,
    ToggleBuffer,
    ToggleRecording {
        at: Timestamp,
    },
    /// The recording writer ended the recording on its own.
    RecordingEnded,
    /// The pipeline did not start.
    PipelineFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Buffering,
    /// `id` is the recording's, which stays when it goes on in a new file.
    Recording {
        id: RecordingId,
        buffering: bool,
        since: Timestamp,
    },
}

/// The session (module doc).
#[derive(Clone, Debug, Default)]
pub(crate) struct Session {
    game: Option<(GameId, Phase)>,
}

/// Why an input was refused.
pub(crate) fn no_game() -> &'static str {
    t!("session.no_game")
}

impl Session {
    pub(crate) fn game(&self) -> Option<&GameId> {
        self.game.as_ref().map(|(game, _)| game)
    }

    /// The pipeline runs.
    pub(crate) fn pipeline_runs(&self) -> bool {
        self.game.as_ref().is_some_and(|(_, phase)| *phase != Phase::Idle)
    }

    /// A long recording runs.
    pub(crate) fn recording(&self) -> bool {
        matches!(self.game, Some((_, Phase::Recording { .. })))
    }

    /// The long recording that runs.
    pub(crate) fn recording_id(&self) -> Option<RecordingId> {
        let Some((_, Phase::Recording { id, .. })) = self.game else { return None };
        Some(id)
    }

    /// Clips may be cut from the ring.
    pub(crate) fn buffering(&self) -> bool {
        matches!(self.game, Some((_, Phase::Buffering | Phase::Recording { buffering: true, .. })))
    }

    /// Whether the step from `self` to `next` with `effects` ends what the pending auto clips wait
    /// for (module doc, Pending auto clips).
    pub(crate) fn ends_pending_clips(&self, next: &Self, effects: &[Effect]) -> bool {
        effects.contains(&Effect::StopPipeline)
            || (self.buffering() && !next.buffering())
            || (self.game().is_some() && self.game() != next.game())
    }

    /// The state the status reports at `now`.
    pub(crate) fn state(&self, now: Timestamp) -> RecorderState {
        let Some((game, phase)) = &self.game else { return RecorderState::WaitingForGame };
        let game = game.clone();
        match *phase {
            Phase::Idle => RecorderState::Idle { game },
            Phase::Buffering => RecorderState::Buffering { game },
            Phase::Recording { id, buffering, since } => {
                RecorderState::Recording { game, id, buffering, elapsed: now.since(since) }
            }
        }
    }

    /// Applies `input`; the effects to carry out, or the reason it was refused.
    pub(crate) fn apply(
        &mut self,
        input: Input,
        buffer_with_game: bool,
        now: Timestamp,
    ) -> Result<Vec<Effect>, &'static str> {
        match input {
            Input::GameSeen { game, restart } => {
                Ok(self.game_seen(game, restart, buffer_with_game, now))
            }
            Input::GameGone => Ok(self.end_game()),
            Input::NewTarget => Ok(self.new_target(now)),
            input => match self.game.as_mut() {
                Some((_, phase)) => Ok(step(phase, input)),
                None if matches!(input, Input::ToggleBuffer | Input::ToggleRecording { .. }) => {
                    Err(no_game())
                }
                None => Ok(Vec::new()),
            },
        }
    }

    fn game_seen(
        &mut self,
        game: GameId,
        restart: bool,
        buffer_with_game: bool,
        now: Timestamp,
    ) -> Vec<Effect> {
        use Effect::{EndRecording, StartPipeline, StartRecording, StopPipeline};
        match self.game.as_mut() {
            Some((current, phase)) => {
                debug_assert_eq!(*current, game, "a run's session sees its own game only");
                match (*phase, restart) {
                    (_, false) | (Phase::Idle, true) => vec![],
                    (Phase::Buffering, true) => vec![StopPipeline, StartPipeline],
                    (Phase::Recording { id, buffering, .. }, true) => {
                        *phase = Phase::Recording { id, buffering, since: now };
                        vec![EndRecording, StopPipeline, StartPipeline, StartRecording]
                    }
                }
            }
            None if buffer_with_game => {
                self.game = Some((game, Phase::Buffering));
                vec![StartPipeline]
            }
            None => {
                self.game = Some((game, Phase::Idle));
                vec![]
            }
        }
    }

    /// The effects of a new capture target of the run's game at `now` (module doc, New
    /// target).
    fn new_target(&mut self, now: Timestamp) -> Vec<Effect> {
        use Effect::{EndRecording, Retarget, StartRecording};
        let Some((_, phase)) = self.game.as_mut() else { return vec![] };
        match *phase {
            Phase::Idle => vec![],
            Phase::Buffering => vec![Retarget],
            Phase::Recording { id, buffering, .. } => {
                *phase = Phase::Recording { id, buffering, since: now };
                vec![EndRecording, Retarget, StartRecording]
            }
        }
    }

    /// The effects of the run's game going away, which clears it.
    fn end_game(&mut self) -> Vec<Effect> {
        match self.game.take() {
            Some((_, Phase::Buffering)) => vec![Effect::StopPipeline],
            Some((_, Phase::Recording { .. })) => vec![Effect::EndRecording, Effect::StopPipeline],
            Some((_, Phase::Idle)) | None => vec![],
        }
    }
}

/// A toggle, a recording's end or a failed start, in a session with a game.
fn step(phase: &mut Phase, input: Input) -> Vec<Effect> {
    use Effect::{EndRecording, StartPipeline, StartRecording, StopPipeline, StopRecording};
    let (next, effects) = match (input, *phase) {
        (Input::ToggleBuffer, Phase::Idle) => (Phase::Buffering, vec![StartPipeline]),
        (Input::ToggleBuffer, Phase::Buffering) => (Phase::Idle, vec![StopPipeline]),
        (Input::ToggleBuffer, Phase::Recording { id, buffering, since }) => {
            (Phase::Recording { id, buffering: !buffering, since }, vec![])
        }
        (Input::ToggleRecording { at }, Phase::Idle) => {
            (began(at, false), vec![StartPipeline, StartRecording])
        }
        (Input::ToggleRecording { at }, Phase::Buffering) => {
            (began(at, true), vec![StartRecording])
        }
        (Input::ToggleRecording { .. }, Phase::Recording { buffering, .. }) => {
            let (next, mut effects) = after_recording(buffering);
            effects.insert(0, if effects.is_empty() { StopRecording } else { EndRecording });
            (next, effects)
        }
        (Input::RecordingEnded, Phase::Recording { buffering, .. }) => after_recording(buffering),
        (Input::PipelineFailed, _) => (Phase::Idle, vec![]),
        (Input::RecordingEnded, current @ (Phase::Idle | Phase::Buffering))
        | (Input::GameSeen { .. } | Input::GameGone | Input::NewTarget, current) => {
            (current, vec![])
        }
    };
    *phase = next;
    effects
}

/// A recording from `at` on. No two begin at the same time of the clock, so that names it.
const fn began(at: Timestamp, buffering: bool) -> Phase {
    let id = RecordingId(at.as_hns().cast_unsigned());
    Phase::Recording { id, buffering, since: at }
}

/// The phase after a recording and the effects to get there.
fn after_recording(buffering: bool) -> (Phase, Vec<Effect>) {
    if buffering { (Phase::Buffering, vec![]) } else { (Phase::Idle, vec![Effect::StopPipeline]) }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
