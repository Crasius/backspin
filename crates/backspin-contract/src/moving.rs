//! The move of many clips from one storage to another, to this PC or into a folder, as the app orders it
//! and the host says how it goes.
//!
//! The move is the host's (`bsp_storage::carry`): it goes on while the app is closed, and from the disk
//! when the host starts again. There is one at a time. The app starts it with [`MoveAsk::Start`]; from
//! then on, and at every start of the app, it hears the whole state ([`MoveState`]) whenever that
//! changes, at most five times a second.

use serde::{Deserialize, Serialize};

use crate::clip::ClipId;
use crate::is_default;

/// What the user asks of the move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveAsk {
    /// Starts one with these clips, each with its bytes, in the order they go.
    Start(MoveWay, Vec<(ClipId, u64)>),
    /// Stops it at once. What was sent of a clip stays for the next one.
    Stop,
    /// Goes on with one that was stopped or waits for the user, the clips that failed among the rest.
    GoOn,
    /// Forgets one that is over.
    Close,
}

/// From where to where. A storage goes by the name clips know their copies there by
/// ([`crate::link::AddonState::storage`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveWay {
    pub from: String,
    pub to: MoveTo,
    /// The copies it leaves behind are deleted, each once the clip is where it goes.
    pub deletes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveTo {
    Storage(String),
    ThisPc,
    Folder(String),
}

/// How the move stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveState {
    pub way: MoveWay,
    pub clips: u64,
    pub bytes: u64,
    pub done: u64,
    /// The bytes that are where they go.
    pub done_bytes: u64,
    /// Bytes a second now.
    #[serde(default, skip_serializing_if = "is_default")]
    pub rate: u64,
    /// Seconds the rest takes at the pace so far; none while nobody can tell.
    #[serde(default, skip_serializing_if = "is_default")]
    pub left_s: Option<u64>,
    /// Seconds the whole took, once it ended; none where nobody can tell.
    #[serde(default, skip_serializing_if = "is_default")]
    pub took_s: Option<u64>,
    /// The clips on their way.
    #[serde(default, skip_serializing_if = "is_default")]
    pub under_way: Vec<ClipUnderWay>,
    /// How many clips did not go, and the last [`FAILED_SHOWN`] of them, the newest first, each with why.
    #[serde(default, skip_serializing_if = "is_default")]
    pub failed: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub why: Vec<(ClipId, String)>,
    /// How many clips went though a file of theirs is still where they were, and why it is of the last one.
    #[serde(default, skip_serializing_if = "is_default")]
    pub left_there: Option<(u64, String)>,
    /// Of how many clips an older copy stays at the storage they went to, beside the new one.
    #[serde(default, skip_serializing_if = "is_default")]
    pub twice: u64,
    pub stand: MoveStand,
    /// What it waits for by itself while nothing goes, as a storage that is off or a line that is down.
    #[serde(default, skip_serializing_if = "is_default")]
    pub waits: Option<String>,
    /// It was told to stop, and what is under way ends.
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_stopping: bool,
}

/// Clips that failed in one [`MoveState`]. A move that does not go stops after a few by itself, so more
/// are the exception.
pub const FAILED_SHOWN: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipUnderWay {
    pub clip: ClipId,
    pub bytes: u64,
    pub done: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveStand {
    Goes,
    /// It waits for the user, and why.
    Holds(String),
    /// The user stopped it.
    Stopped,
    /// Every clip had its turn.
    Ended,
}
