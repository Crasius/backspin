//! What an operation that failed says of it.

use serde::{Deserialize, Serialize};

/// Why an operation failed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fault {
    pub kind: FaultKind,
    /// What happened, for the log and the developer.
    pub text: String,
}

/// Why an operation did not work, for code that goes on another way then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaultKind {
    /// The add-on has no permission for it.
    NotAllowed,
    /// The thing asked for does not exist: the clip, the file, the other add-on.
    Missing,
    /// What only the user can give is not there: a key nobody entered, an account that is signed
    /// out. It says nothing about the thing asked for.
    NotSetUp,
    /// No answer: the network, the recorder.
    Unreachable,
    /// Something else goes first.
    Busy,
    /// It broke off on its way and may have been done all the same, such as a message that was sent
    /// and never confirmed. Nothing tries it again by itself.
    Lost,
    /// The user said no.
    Declined,
    /// There is no room for it.
    Full,
    /// It was tried and did not work: whatever has no word of its own above, or one this version
    /// does not know yet.
    #[default]
    #[serde(other)]
    Failed,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Fault {}
