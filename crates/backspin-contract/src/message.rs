//! The messages between an add-on and the host.
//!
//! An add-on is one thread that is asked one thing at a time: `handle` takes a [`ToAddon`] and
//! gives back every [`FromAddon`] it caused. The same list of messages always gives the same
//! answers, so a run can be written down and played again.

use serde::{Deserialize, Serialize};

use crate::Blob;
use crate::clip::ClipId;
use crate::op::{Fault, Op};
use crate::package::Setup;
use crate::place::Subject;
use crate::view::Value;

/// A view that is being shown; the app's number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ViewId(pub u64);

/// An operation the add-on waits for; the add-on's number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ticket(pub u64);

/// What the host tells an add-on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToAddon {
    /// Say what you add ([`FromAddon::Setup`]). Sent alone when a package is made, and first
    /// whenever an add-on starts.
    Setup,
    /// A place appears. The add-on answers now and again whenever its answer changes.
    Show { view: ViewId, contribution: String, subject: Subject },
    /// The place is gone.
    Hide(ViewId),
    /// The user did something in a view. `revision` is the answer they saw.
    Act { view: ViewId, revision: u64, action: u32, value: Value },
    /// A contribution that runs was picked: a menu entry, a command, a tool.
    Run { contribution: String, subject: Subject },
    /// An operation ended. Every [`FromAddon::Do`] gets exactly one, also when nobody waits for
    /// it, unless it was cancelled.
    Done { ticket: Ticket, result: Result<Blob, Fault> },
    /// An operation goes on: how far it is, or a first part of its result.
    Progress { ticket: Ticket, data: Blob },
    /// Something happened that the add-on listens to.
    Event { topic: String, data: Blob },
    /// Another add-on calls an interface of this one.
    Call { call: u64, interface: String, method: String, args: Blob },
    /// What the add-on may have read has changed.
    Changed(Changed),
}

/// What changed outside the add-on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Changed {
    /// These clips; an empty list means the whole library.
    Clips(Vec<ClipId>),
    Settings,
    Saved(String),
    Running,
    Language,
}

/// What an add-on wants done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromAddon {
    Setup(Box<Setup>),
    /// What a view shows, the whole of it: an encoded [`crate::place::Content`]. The host passes
    /// it on to the app without opening it. Empty when it looks as before and only a click on it
    /// may mean something newer.
    Shown {
        view: ViewId,
        revision: u64,
        content: Blob,
    },
    Do {
        ticket: Ticket,
        op: Op,
    },
    /// The add-on no longer wants the result.
    Cancel(Ticket),
    Publish {
        topic: String,
        data: Blob,
    },
    /// The result of a [`ToAddon::Call`].
    Returned {
        call: u64,
        result: Result<Blob, Fault>,
    },
    Log {
        level: Level,
        text: String,
    },
    /// Something the user started did not work. The app shows `text`, the log keeps `detail`.
    Failed {
        what: String,
        text: String,
        detail: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

/// The topics Backspin itself publishes, with what each carries.
pub mod topic {
    /// A clip was saved. A [`super::ClipId`].
    pub const CLIP_SAVED: &str = "backspin/clip-saved";
    /// A game started or ended. [`super::GameRun`].
    pub const GAME_STARTED: &str = "backspin/game-started";
    pub const GAME_ENDED: &str = "backspin/game-ended";
    /// A match of a game began or is over, as the add-on of the game says. [`super::GameRun`],
    /// with the times of the match.
    pub const MATCH_STARTED: &str = "game/match-started";
    pub const MATCH_ENDED: &str = "game/match-ended";
    /// The user picked something on a game's source the add-on declared
    /// ([`crate::package::Source`]). [`super::Fed`].
    pub const FED: &str = "backspin/fed";
}

/// A run of a game, or of one match in it, from its start to its end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameRun {
    pub game: String,
    pub game_name: String,
    pub started: crate::clip::Time,
    /// Zero while it runs.
    pub ended: crate::clip::Time,
}

/// What a declared source of a game delivered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fed {
    pub game: String,
    /// The source's name in the add-on.
    pub source: String,
    pub data: Blob,
    pub at: crate::clip::Time,
}
