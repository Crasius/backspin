//! The messages of a storage's control pipe: [`ToStorage`] from the app, [`FromStorage`] from the
//! engine, as JSON in frames of at most 1 MiB.
//!
//! - [`status`]: what the storage's background work does now.
//! - [`slot`]: what it has to say about single clips, for the spots the app draws.
//! - [`action`]: what it offers in a clip's menu and what a finished job did.
//! - [`stream`]: the tracks of a clip opened for the player.
//!
//! **Shape.** Both enums are adjacently tagged (`{"type": "open_stream", "body": {...}}`), like
//! the recorder's pipe. A peer that receives a variant it does not know gets a decode error
//! for that one message and keeps the connection; the storage answers one with
//! [`FromStorage::CommandFailed`].
//!
//! **The first message** is [`ToStorage::Hello`]; the storage answers [`FromStorage::Welcome`], or
//! [`FromStorage::Refused`] to an app of another version ([`super::VERSION`]). The app sends
//! nothing else before the answer.
//!
//! **Numbers the app chooses.** A menu's ask, a job and a stream are each named by a number the app
//! picked when it asked, so an answer needs no pairing: the storage repeats the number. Numbers are
//! never reused within one connection.
//!
//! **Pushed, never polled.** [`FromStorage::Status`], [`FromStorage::Slots`],
//! [`FromStorage::Progress`] and [`FromStorage::ClipChanged`] come when something changed. The
//! app's link thread keeps the last state and the app's frame reads that; no frame calls the pipe.

pub mod action;
pub mod slot;
pub mod status;
pub mod stream;

use serde::{Deserialize, Serialize};

pub use action::{Action, ClipOffer, Outcome};
pub use slot::{ClipSlot, Phase, Progress};
pub use status::Status;
pub use stream::{StreamState, Track, Want};

/// What the app asks a storage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum ToStorage {
    /// The session's first message: the messages the app speaks ([`super::VERSION`]), its version
    /// for the log, and the tag of the language it shows.
    Hello {
        version: u32,
        base_version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    /// The user chose another language: say everything in `tag` from now on, and send again what
    /// was pushed in words ([`FromStorage::Status`], [`FromStorage::Slots`]).
    SetLanguage {
        tag: String,
    },
    /// Answer with one [`FromStorage::Status`] to this client.
    QueryStatus,
    /// Stop the background work until [`ToStorage::Resume`].
    Pause,
    Resume,
    /// The library shows (`on`) or no longer does: push [`FromStorage::Slots`] while it shows.
    Watch {
        on: bool,
    },
    /// A clip's menu opened: ask `ask` for what the storage offers for each of `clips`, the
    /// clicked clip first, at most [`action::MAX_ASKED`] (`action`, One ask per menu). Answer
    /// with [`FromStorage::Actions`] under `ask`.
    ClipActions {
        ask: u64,
        clips: Vec<String>,
        /// Where the video of the first of `clips` is, or was for one that is only on a copy: a
        /// storage that has not read the library since the clip was made finds it without a scan.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        video: Option<String>,
    },
    /// Run action `action` on `clip` as job `job`.
    Invoke {
        job: u64,
        action: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<String>,
    },
    /// Stop job `job`; the storage ends it with [`FromStorage::Failed`] or [`FromStorage::Done`].
    Cancel {
        job: u64,
    },
    /// Open `clip`'s copy for the player as stream `stream`.
    OpenStream {
        stream: u32,
        clip: String,
        /// The stream serves a preview of parts of the clip (the library's hover): the storage
        /// fetches what the player reads and a little ahead of it, never the whole clip. Left
        /// out, the stream is a viewer's and the clip may be fetched whole.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        near: bool,
    },
    /// The reader of track `track` of stream `stream` says where it is or what it waits for.
    ReadStream {
        stream: u32,
        track: u32,
        want: Want,
    },
    CloseStream {
        stream: u32,
    },
}

impl ToStorage {
    /// The English name of the message for a failure sentence ("Open stream failed: ...").
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Hello { .. } => "Hello",
            Self::SetLanguage { .. } => "Set the language",
            Self::QueryStatus => "Status",
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Watch { .. } => "Watch",
            Self::ClipActions { .. } => "Clip actions",
            Self::Invoke { .. } => "Run the action",
            Self::Cancel { .. } => "Cancel",
            Self::OpenStream { .. } => "Open stream",
            Self::ReadStream { .. } => "Read stream",
            Self::CloseStream { .. } => "Close stream",
        }
    }
}

/// What a storage tells the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "body")]
pub enum FromStorage {
    /// The answer to [`ToStorage::Hello`]: the same version, and the storage's id.
    Welcome { version: u32, id: String },
    /// The app is of another version; why, in words.
    Refused { reason: String },
    /// The storage's state, on [`ToStorage::QueryStatus`] and whenever it changes, at most once a
    /// second while a clip is in flight (our own bound).
    Status(Status),
    /// Every clip the storage has something live to say about; a clip that is no longer in the
    /// list has nothing. Pushed while the app watches.
    Slots(Vec<ClipSlot>),
    /// The answer to [`ToStorage::ClipActions`] `ask`: one offer per clip it named, in one
    /// message or in several under the same number (`action`, One ask per menu).
    Actions { ask: u64, offers: Vec<ClipOffer> },
    /// Job `job` began.
    Started { job: u64 },
    Progress {
        job: u64,
        #[serde(flatten)]
        progress: Progress,
    },
    /// Job `job` ended well: what it did to the clip, and a sentence for the toast.
    Done {
        job: u64,
        #[serde(default)]
        outcome: Outcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sentence: Option<String>,
    },
    /// Job `job` failed or was cancelled; why, in the user's words.
    Failed { job: u64, sentence: String },
    /// Stream `stream` is open: its one or two tracks.
    Opened { stream: u32, tracks: Vec<Track> },
    /// What is on this PC of track `track` of stream `stream` by now, as `bsp_media::held::HeldMap`
    /// writes it (`stream`, The map).
    Held { stream: u32, track: u32, map: Vec<u8> },
    /// Stream `stream` could not be opened; `retry` says whether "Try again" makes sense.
    StreamFailed { stream: u32, sentence: String, retry: bool },
    StreamState {
        stream: u32,
        #[serde(flatten)]
        state: StreamState,
    },
    /// The storage changed `clip` on the disk (its entry in the sidecar's copies, the video
    /// removed or brought back); the app reads that clip again.
    ClipChanged { clip: String },
    /// A message could not be carried out; `what` is [`ToStorage::label`] or
    /// `"Unknown message"`.
    CommandFailed { what: String, reason: String },
}

impl FromStorage {
    /// The answer to a message that does not decode: another version's, or garbage.
    pub fn undecodable(reason: String) -> Self {
        Self::CommandFailed { what: "Unknown message".to_owned(), reason }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
