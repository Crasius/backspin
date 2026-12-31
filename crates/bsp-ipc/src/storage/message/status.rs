//! What a storage does now: the body of [`super::FromStorage::Status`], pushed when it changes
//! and shown by the app where the settings list the places.
//!
//! Everything is said in words or counts, never in a credential: no field carries a key, a
//! secret or a signed address.

use serde::{Deserialize, Serialize};

/// Clips [`Status::failed`] lists at most, the newest first (our own bound: the status goes
/// over the pipe whole, and a frame holds at most 1 MiB).
pub const MAX_FAILED_LISTED: usize = 64;

/// What a storage's background work does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nothing is set up for it to do.
    #[default]
    Off,
    /// A clip is in flight ([`Status::in_flight`]).
    Working,
    /// Nothing is due, or something holds it back ([`Status::waits_for`]).
    Waiting,
    /// The user paused it.
    Paused,
    /// A problem stops all work until the user acts ([`Status::last_problem`]).
    Stopped,
}

/// The clip in flight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InFlight {
    /// The clip's id as text.
    pub clip: String,
    /// Bytes done, of `total`.
    pub done: u64,
    pub total: u64,
}

/// A clip the storage could not handle and skips until `retry_after`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedClip {
    pub clip: String,
    /// Why, in the user's words.
    pub reason: String,
    /// Milliseconds since the Unix epoch.
    pub retry_after: i64,
}

/// The last problem, in the user's words, and when it happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    pub message: String,
}

/// The space the target gives the user, for a target that sets a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    /// Bytes that count against `limit`.
    pub used: u64,
    pub limit: u64,
    /// A clip that is due does not fit, so new clips stay on this PC until the user makes room.
    /// The storage says it, not the two numbers: a clip can be too large before `used` is `limit`.
    pub full: bool,
}

/// A storage's state as the app shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub activity: Activity,
    /// `Some` while [`Activity::Working`].
    pub in_flight: Option<InFlight>,
    /// Clips due besides the one in flight.
    pub waiting: u32,
    /// Why nothing is in flight now, in words ("A game is running."), while clips wait.
    pub waits_for: Option<String>,
    /// The clips skipped for now, at most [`MAX_FAILED_LISTED`], the newest first.
    pub failed: Vec<FailedClip>,
    pub last_problem: Option<Problem>,
    /// `None` for a target without a limit, and while it is not known.
    pub space: Option<Space>,
    /// Whether copies on the target may be deleted; `None` while it is not known.
    pub can_delete: Option<bool>,
    /// What copies at the place as it is set up now are recorded under
    /// (`bsp_model::clip::ClipCopy::target`); `None` while there is none.
    pub target: Option<String>,
}
