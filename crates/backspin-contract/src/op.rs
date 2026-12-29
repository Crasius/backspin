//! What an add-on can ask for: the services.
//!
//! A [`Question`] is answered at once from what the host holds in memory. An [`Op`] is work: the
//! host starts it, the add-on goes on, and the result comes back with the ticket the add-on gave
//! it. A dropped ticket is a cancelled operation, and everything an add-on started ends with it.
//!
//! **Nothing else exists.** An add-on has no process, window, input or socket of its own, so what
//! it can do is what stands here, and the host checks each one against the permissions
//! ([`Op::needs`]).

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipId, Span, Time};
use crate::package::Permission;
use crate::storage::{SignIn, StorageOp, StorageState};
use crate::view::{Node, Picture, Shows};
use crate::{Blob, input, is_default};

/// A fact the add-on needs at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Question {
    Now,
    /// How far the PC's clock is ahead of UTC at that time, in minutes; summer time counts.
    Offset(Time),
    Clip(ClipId),
    Clips(Query),
    /// Its settings; with a game, as they hold for that game.
    Settings {
        game: Option<String>,
    },
    /// A value it saved, by name.
    Saved(String),
    /// Whether a secret is set. Its value never comes back to an add-on.
    HasSecret(String),
    /// The game that runs, by its id.
    Running,
    /// Its words in the user's language.
    Words,
    /// How its storage does ([`crate::storage`]).
    Storage,
    /// What was recorded of the mouse and the keys in a clip.
    AboutInput(ClipId),
    /// The mouse and the keys in a stretch of it.
    Input {
        clip: ClipId,
        from: Span,
        to: Span,
    },
}

impl Question {
    /// The permission it needs; without it the answer is that there is nothing.
    pub fn needs(&self) -> Option<Permission> {
        match self {
            Self::AboutInput(_) | Self::Input { .. } => Some(Permission::Input),
            _ => None,
        }
    }

    /// The answer where there is nobody to ask: no clip, nothing saved, no game, the year 1970.
    pub fn unanswered(&self) -> Answer {
        match self {
            Self::Now => Answer::Now(Time(0)),
            Self::Offset(_) => Answer::Offset(0),
            Self::Clip(_) => Answer::Clip(None),
            Self::Clips(_) => Answer::Clips(Vec::new()),
            Self::Settings { .. } => Answer::Settings(None),
            Self::Saved(_) => Answer::Saved(None),
            Self::HasSecret(_) => Answer::HasSecret(false),
            Self::Running => Answer::Running(None),
            Self::Words => Answer::Words(None),
            Self::Storage => Answer::Storage(None),
            Self::AboutInput(_) => Answer::AboutInput(None),
            Self::Input { .. } => Answer::Input(None),
        }
    }
}

/// The answer to a [`Question`], in its order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Now(Time),
    Offset(i32),
    Clip(Option<Box<Clip>>),
    Clips(Vec<Clip>),
    Settings(Option<Blob>),
    Saved(Option<Blob>),
    HasSecret(bool),
    Running(Option<String>),
    /// `None` while the user reads English, which stands in the add-on's code.
    Words(Option<Box<Words>>),
    /// `None` for an add-on without a storage.
    Storage(Option<Box<StorageState>>),
    /// Nothing for a clip without recorded input.
    AboutInput(Option<Box<input::About>>),
    Input(Option<Box<input::Input>>),
}

/// The words of an add-on in another language than English.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Words {
    /// `de`. The user's language, also where the add-on has no words in it: numbers and dates
    /// follow it all the same.
    pub language: String,
    /// The messages by the crate that says them and their dotted key: what several add-ons share
    /// brings words of its own.
    pub messages: Messages,
}

/// `{"organise": {"menu.add": "Zur Sammlung hinzufügen"}}`
pub type Messages = std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>;

/// Which clips; nothing set means all of them, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Time>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<Time>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub only_favourites: bool,
    /// Only those that carry this fact (`<add-on>/<name>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Work the host does for an add-on. What each answers with is written beside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    /// Nothing, after a while.
    Sleep(Span),

    // Its own data.
    /// Keeps a value under a name, which may have `/` in it; an empty blob removes it.
    Save {
        name: String,
        value: Blob,
    },
    SaveSettings {
        game: Option<String>,
        value: Blob,
    },
    /// Asks the user for a secret in a dialog of the app, or sets one from a field. Nothing.
    SetSecret {
        name: String,
        value: Option<String>,
    },
    /// Has the user sign in to a service in the browser; the secret of that name is set then.
    /// Nothing.
    SignIn(SignIn),
    /// Ends a sign-in at the service and forgets it here. Nothing.
    SignOut {
        secret: String,
    },
    /// Keeps a picture; the app shows it as [`Picture::Kept`].
    KeepPicture {
        name: String,
        data: Blob,
    },

    // Clips.
    Clips(ClipOp),

    // The world outside.
    /// [`HttpReply`]
    Http(HttpRequest),
    /// A file of a declared folder ([`Permission::Files`]). [`Blob`]
    ReadFile {
        root: String,
        path: String,
    },
    /// The names in a declared folder. `Vec<String>`
    ListFiles {
        root: String,
        path: String,
    },
    /// Serves one clip on the home network until the ticket is dropped. First an [`Offer`] as
    /// progress, then, when it was fetched once, nothing.
    Offer {
        file: Media,
        title: String,
    },

    // The user.
    /// `bool`
    Confirm {
        title: String,
        text: String,
        yes: String,
        is_danger: bool,
    },
    /// A quiet line at the edge of the window. Nothing.
    Tell {
        text: String,
        is_error: bool,
        opens: Option<Target>,
    },
    /// Opens something. Nothing.
    Open(Target),
    Copy(String),
    /// `Option<String>`, the folder the user picked.
    PickFolder {
        title: String,
    },
    /// A dialog of its own; the ticket ends when it closes. The view comes through `Show`.
    Sheet {
        id: String,
        title: String,
        subject: Blob,
        /// Small, and at what the user just clicked: a list to pick from, one setting.
        #[serde(default, skip_serializing_if = "is_default")]
        is_popup: bool,
    },
    CloseSheet {
        id: String,
    },

    // Work the user can watch.
    /// A line in the activity list until the ticket is dropped.
    Job {
        title: String,
    },
    /// How far the job of that ticket is, 0 to 1.
    JobProgress {
        job: u64,
        part: Option<f32>,
        text: String,
    },

    // Pictures and sound.
    Media(MediaOp),

    // The recorder.
    Recorder(RecorderOp),

    /// Its own storage.
    Storage(StorageOp),

    // Other add-ons.
    /// Calls a method of an interface another add-on provides. The method's result as a blob.
    Call {
        interface: String,
        method: String,
        args: Blob,
    },
}

/// What can be done to clips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipOp {
    Tag {
        clips: Vec<ClipId>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    SetTitle {
        clip: ClipId,
        title: String,
    },
    SetFavourite {
        clips: Vec<ClipId>,
        is_on: bool,
    },
    /// Keeps what the add-on knows about clips, under its own id; an empty blob removes it. One
    /// change for all of them.
    SetFacts {
        name: String,
        values: Vec<(ClipId, Blob)>,
    },
    /// Uses a picture as the clip's own.
    SetPicture {
        clip: ClipId,
        picture: Picture,
    },
    /// Moves clips to the bin after the app asked the user.
    Delete(Vec<ClipId>),
}

/// Something the app, or Windows, can open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// A page of an add-on (its own when the id has no `/`).
    Page(String),
    Settings(String),
    Clip {
        clip: ClipId,
        at: Option<Span>,
    },
    /// The wall with these clips only, as a click on a node that shows them does it.
    Wall(Shows),
    /// An address in the browser.
    Url(String),
    /// A clip's file in Windows' Explorer.
    Folder(ClipId),
}

/// A request over HTTPS (or to a loopback port that was declared).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "is_default")]
    pub body: Body,
    /// Headers and addresses with a secret in them: `{name}` stands for the secret, and the
    /// host puts it in when it sends.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// The one root certificate (PEM) a server on this PC (`https://127.0.0.1:..`) must chain to,
    /// for a program that signs its own. Refused for any other host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

/// What a request sends. A clip's file is read and sent by the host and never enters the add-on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Body {
    #[default]
    None,
    Bytes(Blob),
    File(Media),
    /// `multipart/form-data`: fields, then files as field name, file name and file.
    Form {
        fields: Vec<(String, String)>,
        files: Vec<(String, String, Media)>,
    },
}

/// Answers at any status; an error is only a request that got no answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HttpReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Blob,
}

/// A file the host holds for the add-on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Media {
    /// The clip's video as it is.
    Clip(ClipId),
    /// The clip's picture as a JPEG.
    Picture(ClipId),
    /// What a [`MediaOp`] made; gone when the add-on ends.
    Temp(String),
}

/// A clip on offer in the home network.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub url: String,
}

/// Work on pictures and sound, done by the app's own export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MediaOp {
    /// Joins parts of clips into a new one. [`ClipId`]
    Compose(Compose),
    /// A copy that plays anywhere: H.264, one stereo track, no larger than asked. Its height is
    /// the largest of 1440, 1080, 720 and 480 lines that is not above `max_height`, and never
    /// more than the clip's. [`Media`]
    Portable { clip: ClipId, max_height: u32, max_bytes: Option<u64> },
    /// Draws a view as a picture of `size` pixels and keeps it under the name. Whatever its
    /// pixels, the picture is 360 points high (640 by 360 for a wide one), so a view looks the
    /// same at every size. It has the app's dark colours; controls are left out. Nothing.
    Draw { name: String, view: Box<Node>, size: [u32; 2] },
    /// Sound as 48 kHz mono samples, `count` from `from`. [`Samples`]
    ReadSound { clip: ClipId, track: Track, from: u64, count: u32 },
    /// Puts samples in the place of the track's own at `from`.
    WriteSound { clip: ClipId, track: Track, from: u64, samples: Samples },
    /// Makes a copy of the clip with what was written in the place of the track. The clip itself
    /// stays as it is. [`ClipId`]
    CopyWithSound { clip: ClipId, track: Track, title: String },
}

/// A track of a clip's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Track {
    Game,
    Others,
    Microphone,
}

/// Samples from -1 to 1, as little-endian 32-bit floats.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Samples {
    pub data: Blob,
    /// How many samples the whole track has.
    pub total: u64,
}

/// A video made from parts of clips.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compose {
    pub title: String,
    /// The game the new clip belongs to.
    pub game: String,
    pub parts: Vec<Part>,
    /// Stands before the first part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
    /// The tracks it keeps; none named means all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<Track>,
    /// How long the last picture takes to go dark.
    #[serde(skip_serializing_if = "is_default")]
    pub fade_out: Span,
}

/// A stretch of a clip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub clip: ClipId,
    pub from: Span,
    pub to: Span,
}

/// A picture before a video.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    pub picture: Picture,
    pub length: Span,
    /// Whether the new clip shows it as its own picture in the library.
    pub is_clip_picture: bool,
}

/// What an add-on may ask of the recorder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RecorderOp {
    /// Saves the last `length` as a clip, as the key does.
    SaveClip {
        length: Option<Span>,
    },
    Bookmark {
        label: String,
    },
    /// Records until the ticket is dropped. The user's own recording goes first: while one runs
    /// this is refused at once ([`FaultKind::Busy`]), and it never ends one. A recording the
    /// user stops by hand is over: the add-on's next one starts with the next run of the game.
    Record {
        title: String,
    },
    /// What the game says now; written into every clip that is cut from here on.
    Now {
        name: String,
        value: Blob,
    },
    /// Something happened in the game.
    Moments(Vec<Happened>),
}

/// A moment of a running game.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Happened {
    /// One of the kinds the game declared.
    pub kind: String,
    pub at: Time,
    #[serde(default, skip_serializing_if = "is_default")]
    pub value: f64,
}

/// Why an operation failed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fault {
    pub kind: FaultKind,
    /// What happened, for the log and the developer.
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaultKind {
    /// It was tried and did not work.
    #[default]
    Failed,
    /// The add-on has no permission for it.
    NotAllowed,
    /// The thing asked for does not exist: the clip, the file, the other add-on.
    Missing,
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
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Fault {}

impl Op {
    /// Whether it sends a clip's video or picture off this PC ([`Permission::SendClips`]).
    pub fn sends_clips(&self) -> bool {
        let request = match self {
            Self::Http(request) => request,
            Self::Storage(StorageOp::Send(_)) => return true,
            _ => return false,
        };
        match &request.body {
            Body::File(_) => true,
            Body::Form { files, .. } => !files.is_empty(),
            Body::None | Body::Bytes(_) => false,
        }
    }

    /// The permission it needs, beside [`Op::sends_clips`]; `None` for what every add-on may do.
    pub fn needs(&self) -> Option<Permission> {
        match self {
            Self::Http(request) => Some(Permission::Internet(host_of(&request.url).to_owned())),
            Self::ReadFile { root, .. } | Self::ListFiles { root, .. } => {
                Some(Permission::Files(root.clone()))
            }
            Self::Offer { .. } => Some(Permission::HomeNetwork),
            Self::Clips(ClipOp::Delete(_)) => Some(Permission::DeleteClips),
            Self::Clips(ClipOp::SetFacts { .. }) => None,
            Self::Clips(_) => Some(Permission::ChangeClips),
            Self::Media(MediaOp::Compose(_) | MediaOp::CopyWithSound { .. }) => {
                Some(Permission::MakeClips)
            }
            Self::Recorder(RecorderOp::Now { .. } | RecorderOp::Moments(_)) => {
                Some(Permission::Game)
            }
            Self::Recorder(_) => Some(Permission::Record),
            Self::Storage(_) => Some(Permission::Storage),
            Self::SignIn(own) => Some(Permission::Internet(host_of(&own.tokens).to_owned())),
            _ => None,
        }
    }
}

/// The host of an address, without its port; the whole text when it is no address.
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    host.split_once(':').map_or(host, |(host, _)| host)
}
