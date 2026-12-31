//! The move of many clips from one storage to another, to this PC or into a folder, as the app orders it
//! and the host says how it goes.
//!
//! The move is the host's (`bsp_storage::carry`): it goes on while the app is closed, and from the disk
//! when the host starts again. There is one at a time. The app starts it with [`MoveAsk::Start`]; from
//! then on, and at every start of the app, it hears the whole state ([`MoveState`]) whenever that
//! changes, at most five times a second.
//!
//! The state says how many clips the move has something to say of. Which ones the app asks for
//! ([`MoveAsk::Tell`]) when the user wants to see them, page by page ([`MovePage`]): each of the three lists
//! ([`MoveTells`]) only grows while the move goes.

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
    /// Tells the clips of a list from this place in it on; the answer is a [`MovePage`].
    Tell(MoveTells, u64),
}

/// The clips a move has something to say of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveTells {
    /// They did not go, each for a reason.
    Stayed,
    /// They went, and a file of theirs is still at the place they left, each for a reason.
    Left,
    /// They went, and an older copy of theirs stays beside the new one.
    Twice,
}

/// Clips of a page at most: thousands of them with their reasons do not go at once.
pub const PAGE: usize = 500;

/// Some of the clips of a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovePage {
    pub of: MoveTells,
    /// The place of the first one in the list.
    pub from: u64,
    /// Each with why; nothing where the list has none.
    pub clips: Vec<(ClipId, String)>,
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
    /// How many clips did not go, and why, when it is the same reason for all of them.
    #[serde(default, skip_serializing_if = "is_default")]
    pub failed: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub why: Option<String>,
    /// How many clips went though a file of theirs is still where they were, and why, when it is one reason.
    #[serde(default, skip_serializing_if = "is_default")]
    pub left_there: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub why_left: Option<String>,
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
