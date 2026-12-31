//! How a storage goes, for the add-on's own page ([`StorageState`]).

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span, Time};
use crate::is_default;

/// How it goes, for the add-on's own page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageState {
    pub doing: Doing,
    /// In the user's words: why it is so ([`Doing`]).
    #[serde(skip_serializing_if = "is_default")]
    pub because: String,
    /// What a clip on its way waits out now, in the user's words.
    #[serde(skip_serializing_if = "is_default")]
    pub trouble: String,
    #[serde(skip_serializing_if = "is_default")]
    pub is_paused: bool,
    /// The last look at the place ([`super::StorageOp::Check`]).
    pub check: Check,
    /// A look at the place as it is set up now went well, whatever the last one came to.
    #[serde(skip_serializing_if = "is_default")]
    pub has_passed: bool,
    /// The clips on their way, in the order they started.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub going: Vec<ClipId>,
    /// Clips that wait to go; none before the library was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting: Option<u32>,
    /// Clips of this library that lie there, checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stored: Option<u32>,
    /// The stretch of uploads that runs now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<Upload>,
    /// While pictures and marks of clips that are there are left to send.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
    /// How often [`super::StorageOp::TryAgain`] was taken: a page that asked knows by it that it was heard.
    #[serde(skip_serializing_if = "is_default")]
    pub tries: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub speed: Speed,
    /// Clips that lie there and are not in this library, as far as somebody looked
    /// ([`super::StorageOp::BringBack`]).
    #[serde(skip_serializing_if = "is_default")]
    pub missing: u32,
    /// Clips on their way into the library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bringing: Option<Bringing>,
    /// What the last [`super::StorageOp::BringBack`] came to, while Backspin runs. A look at a [`super::Signed`]
    /// place that Backspin made by itself and that broke off is here too, with no clip and the
    /// reason; the next one that ends well takes the reason away.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brought: Option<Brought>,
}

/// The pictures and marks beside videos that are there, of so many clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Details {
    pub done: u32,
    pub total: u32,
    /// 0 to 1; it never runs backwards.
    pub part: f32,
}

/// How fast the line is, and the test of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speed {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<Found>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<SpeedTest>,
    /// Why the last test failed, in the user's words, while no other runs.
    #[serde(skip_serializing_if = "is_default")]
    pub failed: String,
    /// How often [`super::StorageOp::Measure`] was taken, and how many tests found something.
    #[serde(skip_serializing_if = "is_default")]
    pub asks: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub done: u32,
}

/// What a test of the line found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub at: Time,
    /// Bits a second to the place, over as many connections as the clips take.
    pub upload: u64,
}

/// A test of the line that runs, or waits to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeedTest {
    /// Something holds it that passes, a sentence of its own.
    Held(String),
    /// So many clips on their way go first.
    AfterClips(u32),
    /// What was left there unfinished goes first.
    AfterCleanup,
    Starting,
    Uploading {
        /// In seconds.
        left: u32,
        /// Bits a second so far, from its first second on.
        rate: Option<u64>,
    },
    /// Something this version does not know yet.
    #[serde(other)]
    Newer,
}

/// Clips that came into the library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brought {
    pub clips: u32,
    /// Why not all of them, in the user's words.
    #[serde(skip_serializing_if = "is_default")]
    pub because: String,
}

/// How far the missing clips are ([`StorageState::bringing`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bringing {
    pub done: u32,
    /// Zero while it still looks what lies there.
    pub total: u32,
}

/// Clips that did not go and rest for a while.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Failed {
    pub clips: u32,
    /// Clips of which only a picture or marks did not go.
    pub details: u32,
    /// Why the last one did not, in the user's words.
    pub because: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Doing {
    /// There is no place yet, or it is not ready, because ...
    #[default]
    NotReady,
    /// It looks which clips there are.
    Looking,
    /// Everything that is to go is there.
    UpToDate,
    /// Everything but what failed.
    Partly,
    /// Clips are on their way; others wait because ..., if they do.
    Uploading,
    /// Pictures and marks of clips that are there.
    Details,
    /// It tests how fast the line is, before the first clip.
    Testing,
    /// What goes before the first clip ends.
    Starting,
    /// Something holds it that passes: a game, the hours, a busy line.
    Held,
    /// It waits for something, and the reason says all of it: a clip still changes.
    Waiting,
    Paused,
    /// The place refused; it goes on when the user checks it or tries again.
    Stopped,
    /// Something this version does not know yet.
    #[serde(other)]
    Newer,
}

/// What a look at the place found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Check {
    #[default]
    None,
    /// It is about to start.
    Due,
    Running,
    Passed {
        /// Whether files there can be deleted.
        can_delete: bool,
        /// What is free there, when it says so.
        free: Option<u64>,
    },
    /// Why not, in the user's words.
    Failed(String),
    /// Something this version does not know yet.
    #[serde(other)]
    Newer,
}

/// A stretch of uploads, from its first clip to its last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Upload {
    /// Bytes, of the clips that go in this stretch.
    pub sent: u64,
    pub total: u64,
    /// 0 to 1; it never runs backwards when clips join.
    pub part: f32,
    /// Bits a second.
    pub rate: Option<u64>,
    /// How long it still takes, once that is known: in minutes, from an hour on in hours. Below a
    /// minute it is no nearer than that.
    pub left: Option<Span>,
}
