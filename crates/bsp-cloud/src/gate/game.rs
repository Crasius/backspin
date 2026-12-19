//! What the recorder says about games (`docs/architecture.md`, Cloud, The gates, Game).
//!
//! The uploader is a client of the recorder's pipe and feeds every `Status` it reads into a
//! [`GameWatch`]. The watch answers one question for the gate: is the recorder there, and
//! since when has it reported no game. No answer counts as a game: without the recorder
//! nobody knows whether one runs, so nothing uploads.
//!
//! The recorder reports once a second. A report older than [`SILENT_AFTER`] is no answer (a
//! recorder that hangs or a pipe that broke without a close), and the time without a game
//! starts again with the next report: what happened in the silence is unknown.

use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, Timestamp};

/// A last report older than this is no answer (our own: five missed reports).
pub const SILENT_AFTER: TimeSpan = TimeSpan::from_secs(5);

/// What the gate knows of the recorder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorder {
    /// No report, or none for [`SILENT_AFTER`].
    NoAnswer,
    /// A game runs: idle, buffering or recording.
    Game,
    /// The recorder has reported `WaitingForGame` since `since` without a break.
    NoGame { since: Timestamp },
}

/// The recorder's reports, as far as the gate needs them (module doc).
#[derive(Clone, Copy, Debug, Default)]
pub struct GameWatch {
    last_report: Option<Timestamp>,
    no_game_since: Option<Timestamp>,
}

impl GameWatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// A `Status` of the recorder arrived at `now`.
    pub fn report(&mut self, state: &RecorderState, now: Timestamp) {
        if self.silent(now) {
            self.no_game_since = None;
        }
        self.last_report = Some(now);
        if matches!(state, RecorderState::WaitingForGame) {
            self.no_game_since.get_or_insert(now);
        } else {
            self.no_game_since = None;
        }
    }

    /// The pipe to the recorder closed.
    pub fn lost(&mut self) {
        *self = Self::default();
    }

    /// What the gate knows at `now`.
    pub fn recorder(&self, now: Timestamp) -> Recorder {
        if self.silent(now) {
            return Recorder::NoAnswer;
        }
        self.no_game_since.map_or(Recorder::Game, |since| Recorder::NoGame { since })
    }

    fn silent(&self, now: Timestamp) -> bool {
        self.last_report.is_none_or(|last| now.since(last) > SILENT_AFTER)
    }
}
