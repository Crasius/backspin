//! The messages of an add-on's control pipe: [`ToAddon`] from the app, [`FromAddon`] from the
//! add-on, as JSON in frames of at most 1 MiB. The add-on serves the pipe; the app is its client.
//!
//! - [`status`]: what the add-on's background work does now.
//! - [`slot`]: what it has to say about single clips, for the spots the app draws.
//! - [`action`]: what it offers in a clip's menu and what a finished job did.
//! - [`stream`]: the tracks of a clip opened for the player.
//!
//! **Shape.** Both enums are adjacently tagged (`{"type": "open_view", "body": {...}}`), like
//! the recorder's pipe. A peer that receives a variant it does not know gets a decode error
//! for that one message and keeps the connection; the add-on answers one with
//! [`FromAddon::CommandFailed`].
//!
//! **The first message** is [`ToAddon::Hello`]; the add-on answers [`FromAddon::Welcome`] with
//! the contract number it takes and its manifest again, or [`FromAddon::Refused`]. The app
//! sends nothing else before the answer and drops an add-on whose answer names a number the
//! `Hello` did not list.
//!
//! **Numbers the app chooses.** A menu's ask, a job, an open view and a stream are each named
//! by a number the app picked when it asked, so an answer needs no pairing: the add-on repeats
//! the number. Numbers are never reused within one connection.
//!
//! **Pushed, never polled.** [`FromAddon::Status`], [`FromAddon::Slots`], [`FromAddon::Links`],
//! [`FromAddon::Progress`] and [`FromAddon::ClipChanged`] come when something changed. The
//! app's link thread keeps the last state and the app's frame reads that; no frame calls the
//! pipe.
//!
//! **No key on the wire.** No message has a field for a credential ([`crate`], No
//! credential); a test walks every message's field names to hold that.

pub mod action;
pub mod slot;
pub mod status;
pub mod stream;

use serde::{Deserialize, Serialize};

use crate::manifest::Manifest;
pub use action::{Action, ClipOffer, Outcome};
pub use slot::{ClipLink, ClipSlot, Doing, Links, Phase, Progress, Step};
pub use status::Status;
pub use stream::{StreamState, Track};

/// What the app asks an add-on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum ToAddon {
    /// The session's first message: the contract numbers the base speaks, the newest first,
    /// and the base's version for the add-on's log.
    Hello {
        contracts: Vec<u32>,
        base_version: String,
        /// The tag of the language the app shows; left out by a base from before languages.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    /// The user chose another language: say everything in `tag` from now on, and send again what
    /// was pushed in words ([`FromAddon::Status`], [`FromAddon::Slots`]).
    SetLanguage {
        tag: String,
    },
    /// Answer with one [`FromAddon::Status`] to this client (also the readiness probe).
    QueryStatus,
    /// Stop the background work until [`ToAddon::Resume`].
    Pause,
    Resume,
    /// End the program: the add-on was switched off, or the base updates it.
    Shutdown,
    /// The library shows (`on`) or no longer does: push [`FromAddon::Slots`] and, from an add-on
    /// that makes links, [`FromAddon::Links`] while it shows.
    Watch {
        on: bool,
    },
    /// A clip's menu opened: ask `ask` for what the add-on offers for each of `clips`, the
    /// clicked clip first, at most [`action::MAX_ASKED`] (`action`, One ask per menu). Answer
    /// with [`FromAddon::Actions`] under `ask`.
    ClipActions {
        ask: u64,
        clips: Vec<String>,
        /// The app puts the text a finished job carries ([`FromAddon::Done`], `copies`) on the
        /// clipboard. Left out by a base that does not: an add-on then offers no entry whose job
        /// ends in one.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        copies_text: bool,
        /// Where the video of the first of `clips` is, or was for one that is only on a copy: an
        /// add-on that has not read the library since the clip was made finds it without a scan.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        video: Option<String>,
    },
    /// Run action `action` as job `job`: on `clip`, or on none for an action of the add-on
    /// itself, with the `choice` of its confirmation when it asked one.
    Invoke {
        job: u64,
        action: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<String>,
    },
    /// Stop job `job`; the add-on ends it with [`FromAddon::Failed`] or [`FromAddon::Done`].
    Cancel {
        job: u64,
    },
    /// Open the declared view `view` as open view `open`, for `clip` or for none. `section` is
    /// the token of the shared section the app created for it ([`crate::section::names`]).
    /// The frames themselves never use the pipe.
    OpenView {
        open: u32,
        view: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
        section: String,
    },
    CloseView {
        open: u32,
    },
    /// Open `clip`'s copy for the player as stream `stream`.
    OpenStream {
        stream: u32,
        clip: String,
        /// The stream serves a preview of parts of the clip (the library's hover): the add-on
        /// fetches what the player reads and a little ahead of it, never the whole clip. Left
        /// out, the stream is a viewer's and the add-on may fetch the clip whole.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        near: bool,
    },
    CloseStream {
        stream: u32,
    },
}

impl ToAddon {
    /// The English name of the message for a failure sentence ("Open view failed: ...").
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Hello { .. } => "Hello",
            Self::SetLanguage { .. } => "Set the language",
            Self::QueryStatus => "Status",
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Shutdown => "Stop the add-on",
            Self::Watch { .. } => "Watch",
            Self::ClipActions { .. } => "Clip actions",
            Self::Invoke { .. } => "Run the action",
            Self::Cancel { .. } => "Cancel",
            Self::OpenView { .. } => "Open view",
            Self::CloseView { .. } => "Close view",
            Self::OpenStream { .. } => "Open stream",
            Self::CloseStream { .. } => "Close stream",
        }
    }
}

/// What an add-on tells the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum FromAddon {
    /// The answer to [`ToAddon::Hello`]: the contract number the add-on takes, one of those
    /// the `Hello` listed, and its manifest as it was built with.
    Welcome {
        contract: u32,
        manifest: Box<Manifest>,
    },
    /// The add-on speaks none of the numbers the `Hello` listed, or cannot run; why, in words.
    Refused {
        reason: String,
    },
    /// The add-on's state, on [`ToAddon::QueryStatus`] and whenever it changes, at most once a
    /// second while a clip is in flight (our own bound).
    Status(Status),
    /// Every clip the add-on has something live to say about; a clip that is no longer in the
    /// list has nothing. Pushed while the app watches.
    Slots(Vec<ClipSlot>),
    /// Every match the add-on knows, the newest first. Pushed while the app watches.
    Matches(Vec<slot::Match>),
    /// Every public link to a clip, and whether new ones can be made. Pushed while the app watches.
    Links(Links),
    /// The answer to [`ToAddon::ClipActions`] `ask`: one offer per clip it named, in one
    /// message or in several under the same number (`action`, One ask per menu).
    Actions {
        ask: u64,
        offers: Vec<ClipOffer>,
    },
    /// Job `job` began.
    Started {
        job: u64,
    },
    Progress {
        job: u64,
        #[serde(flatten)]
        progress: Progress,
        /// The step the progress counts, of a job in steps.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<Step>,
    },
    /// Job `job` ended well: what it did to the clip, and a sentence for the toast.
    Done {
        job: u64,
        #[serde(default)]
        outcome: Outcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sentence: Option<String>,
        /// A text the job made for the user, which the app puts on the clipboard: only from an
        /// entry offered to an ask that said `copies_text`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        copies: Option<String>,
    },
    /// Job `job` failed or was cancelled; why, in the user's words.
    Failed {
        job: u64,
        sentence: String,
    },
    /// Open view `open` runs; its first paint list follows through the section.
    ViewOpened {
        open: u32,
    },
    ViewFailed {
        open: u32,
        sentence: String,
    },
    /// A sheet closed itself: `done`, or cancelled.
    ViewResult {
        open: u32,
        done: bool,
    },
    /// Stream `stream` is open: its one or two tracks.
    Opened {
        stream: u32,
        tracks: Vec<Track>,
    },
    /// Stream `stream` could not be opened; `retry` says whether "Try again" makes sense.
    StreamFailed {
        stream: u32,
        sentence: String,
        retry: bool,
    },
    StreamState {
        stream: u32,
        #[serde(flatten)]
        state: StreamState,
    },
    /// The add-on changed `clip` on the disk (its entry in the sidecar's copies, the video
    /// removed or brought back); the app reads that clip again.
    ClipChanged {
        clip: String,
    },
    /// A message could not be carried out; `what` is [`ToAddon::label`] or
    /// `"Unknown message"`.
    CommandFailed {
        what: String,
        reason: String,
    },
}

impl FromAddon {
    /// The answer to a message that does not decode: another contract's, or garbage.
    pub fn undecodable(reason: String) -> Self {
        Self::CommandFailed { what: "Unknown message".to_owned(), reason }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
