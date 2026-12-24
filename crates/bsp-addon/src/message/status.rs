//! What an add-on does now: the body of [`super::FromAddon::Status`], pushed when it changes
//! and shown by the app in its status line and on the add-on's row of the add-ons page.
//!
//! Everything is said in words or counts, never in a credential: no field carries a key, a
//! secret or a signed address.

use serde::{Deserialize, Serialize};

/// Clips [`Status::failed`] lists at most, the newest first (our own bound: the status goes
/// over the pipe whole, and a frame holds at most 1 MiB).
pub const MAX_FAILED_LISTED: usize = 64;

/// What an add-on's background work does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nothing is set up for it to do; the program is about to end.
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

impl Activity {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Working => "Working",
            Self::Waiting => "Waiting",
            Self::Paused => "Paused",
            Self::Stopped => "Stopped",
        }
    }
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

/// A clip the add-on could not handle and skips until `retry_after`.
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

/// The space the add-on's target gives the user, for a target that sets a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    /// Bytes that count against `limit`.
    pub used: u64,
    pub limit: u64,
    /// A clip that is due does not fit, so new clips stay on this PC until the user makes room.
    /// The add-on says it, not the two numbers: a clip can be too large before `used` is `limit`.
    pub full: bool,
}

/// An add-on's state as the app shows it.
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
    /// `None` for a target without a limit, and while the add-on does not know it.
    pub space: Option<Space>,
    /// Whether the add-on may delete copies on its target; `None` while it does not know.
    pub can_delete: Option<bool>,
}

impl Status {
    /// Whether `clip` is the one in flight.
    pub fn is_in_flight(&self, clip: &str) -> bool {
        self.in_flight.as_ref().is_some_and(|flight| flight.clip == clip)
    }

    /// The failure of `clip`, while it is skipped.
    pub fn failure(&self, clip: &str) -> Option<&FailedClip> {
        self.failed.iter().find(|failed| failed.clip == clip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_tells_the_clip_in_flight_and_the_ones_that_failed() {
        let status = Status {
            activity: Activity::Working,
            in_flight: Some(InFlight { clip: "01".to_owned(), done: 16, total: 300 }),
            failed: vec![FailedClip {
                clip: "02".to_owned(),
                reason: "The bucket refused the file.".to_owned(),
                retry_after: 1,
            }],
            ..Status::default()
        };
        assert!(status.is_in_flight("01") && !status.is_in_flight("02"));
        assert_eq!(status.failure("02").map(|failed| failed.retry_after), Some(1));
        assert_eq!(status.failure("01"), None);
        let off: Status = serde_json::from_str("{}").unwrap();
        assert_eq!((off.activity, off.activity.label()), (Activity::Off, "Off"));
    }
}
