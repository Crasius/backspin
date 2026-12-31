//! The messages between an add-on and the host.
//!
//! An add-on is one thread that is asked one thing at a time: `handle` takes a [`ToAddon`] and
//! gives back every [`FromAddon`] it caused. The same list of messages always gives the same
//! answers, so a run can be written down and played again.

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipId};
use crate::op::{Fault, Op};
use crate::package::Setup;
use crate::place::Subject;
use crate::view::Value;
use crate::{Blob, is_default};

/// A view that is being shown; the app's number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ViewId(pub u64);

/// An operation the add-on waits for; the add-on's number for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ticket(pub u64);

/// The most clips of a list in one message.
pub const PORTION: usize = 1000;

/// What the host tells an add-on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToAddon {
    /// Say what you add ([`FromAddon::Setup`]). Sent alone when a package is made, and first
    /// whenever an add-on starts.
    Setup,
    /// The first clips of a subject too long for one message ([`PORTION`]). They stand before
    /// those of the [`ToAddon::Show`] of the same view that follows.
    Ahead { view: ViewId, clips: Vec<Clip> },
    /// A place appears. The add-on answers now and again whenever its answer changes. It can come
    /// again for the same view: with another subject, or with the same one when the app lost what
    /// came. Each time the first answer is the whole of it.
    Show { view: ViewId, contribution: String, subject: Subject },
    /// Clips of a view's subject are different: these take the place of those of their ids, one it
    /// does not have stands where its time puts it (the newest first), and those of `gone` leave it.
    Update { view: ViewId, clips: Vec<Clip>, gone: Vec<ClipId> },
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
    /// Another add-on calls an interface of this one. `shape` is the one of [`Op::Call`].
    Call {
        call: u64,
        interface: String,
        method: String,
        args: Blob,
        #[serde(default, skip_serializing_if = "is_default")]
        shape: u64,
    },
    /// What the add-on may have read has changed.
    Changed(Changed),
    /// A message this version does not know yet; it is passed over.
    #[serde(other)]
    Newer,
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
    /// A new day began where the user is.
    Day,
    /// How its storage does; while clips go up at most once a second.
    Storage,
    /// Who has something in a region or an area.
    Guests,
    /// Which other add-ons work here ([`crate::op::Question::Has`]).
    Addons,
    /// Something this version does not know yet, so nothing here has read it.
    #[serde(other)]
    Newer,
}

/// What an add-on wants done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FromAddon {
    /// What it adds, and with which generation of the contract it was made
    /// ([`crate::CONTRACT`]): only the module itself knows that.
    Setup {
        contract: u32,
        setup: Box<Setup>,
    },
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
    /// A clip was saved. A [`super::ClipId`]. Each comes at least once: the same one may come again
    /// after a crash, or when Backspin was closed right then.
    pub const CLIP_SAVED: &str = "backspin/clip-saved";
    /// A game started or ended. [`super::GameRun`].
    pub const GAME_STARTED: &str = "backspin/game-started";
    pub const GAME_ENDED: &str = "backspin/game-ended";
}

/// Names a run of a game ([`GameRun`]).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct RunId(pub u64);

/// A run of a game, from its start to its end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameRun {
    /// This run and no other; the same game started again has another one.
    pub id: RunId,
    pub game: String,
    pub game_name: String,
    pub started: crate::clip::Time,
    /// Zero while it runs.
    pub ended: crate::clip::Time,
}
