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

use crate::clip::{Clip, ClipId, Span, Time, secs};
use crate::message::{GameRun, RunId, Ticket};
use crate::package::{Permission, is_host};
use crate::storage::{Plays, StorageOp, StorageState};
use crate::view::{Node, Picture, Shows, Tone};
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
    /// What public links to a clip would play; `account` is the one of its [`Signed`] place whose
    /// copy counts.
    ///
    /// [`Signed`]: crate::storage::Signed
    Plays {
        clip: ClipId,
        account: String,
    },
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
            Self::Running => Answer::Running(Vec::new()),
            Self::Words => Answer::Words(None),
            Self::Storage => Answer::Storage(None),
            Self::Plays { .. } => Answer::Plays(None),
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
    /// As in [`crate::link::ToHost::Running`].
    Running(Vec<GameRun>),
    /// `None` while the user reads English, which stands in the add-on's code.
    Words(Option<Box<Words>>),
    /// `None` for an add-on without a storage.
    Storage(Option<Box<StorageState>>),
    /// Nothing for a clip that is not there.
    Plays(Option<Box<Plays>>),
    /// Nothing for a clip without recorded input.
    AboutInput(Option<Box<input::About>>),
    Input(Option<Box<input::Input>>),
    /// What this version does not know yet; nobody here asked for it.
    #[serde(other)]
    Newer,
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

/// Work the host does for an add-on. What each answers with is written beside it, by its name in
/// [`crate::answer`]; the others answer with nothing once they are done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    /// After a while.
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
    /// Asks the user for a secret in a dialog of the app. Its value goes to the app alone, so there
    /// is no operation with one: a secret comes from the user or from a sign-in.
    AskSecret {
        name: String,
    },
    /// Forgets a secret.
    ForgetSecret {
        name: String,
    },
    /// Has the user sign in to a service in the browser; the secret of that name is set then.
    SignIn(SignIn),
    /// Where the browser goes that waits at the end of a sign-in ([`SignIn::leads_on`]). Without a
    /// page it says that the user can go back to Backspin.
    LeadOn {
        secret: String,
        page: Option<String>,
    },
    /// Opens the page of a sign-in that still waits for the browser once more. It then waits as
    /// long as at first.
    OpenAgain {
        secret: String,
    },
    /// Ends a sign-in at the service and forgets it here.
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
    /// [`answer::REPLY`](crate::answer::REPLY)
    Http(HttpRequest),
    /// A file of a declared folder ([`Permission::Files`]). [`answer::FILE`](crate::answer::FILE)
    ReadFile {
        root: String,
        path: String,
    },
    /// The names in a declared folder. [`answer::NAMES`](crate::answer::NAMES)
    ListFiles {
        root: String,
        path: String,
    },
    /// Serves one clip on the home network until the ticket is dropped. First
    /// [`answer::OFFER`](crate::answer::OFFER) as progress; it is done when it was fetched once.
    Offer {
        file: Media,
        title: String,
    },

    // The user.
    /// Done when the user said yes; [`FaultKind::Declined`] otherwise.
    Confirm {
        title: String,
        text: String,
        yes: String,
        is_danger: bool,
    },
    /// A quiet line at the edge of the window: [`Tone::Good`] for what is done, [`Tone::Bad`] for
    /// what went wrong, any other tone for a word.
    Tell {
        text: String,
        tone: Tone,
        opens: Option<Target>,
    },
    /// Opens something.
    Open(Target),
    Copy(String),
    /// The folder the user picks. [`answer::FOLDER`](crate::answer::FOLDER)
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
        job: Ticket,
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
        /// The types of its arguments and of its result as one number, so that two sides that were
        /// built for different ones notice; 0 when the caller does not say.
        #[serde(default, skip_serializing_if = "is_default")]
        shape: u64,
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
    /// The panel with a clip's details beside the wall.
    Details(ClipId),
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
    /// How long the server may take to begin its answer once it has the whole request;
    /// [`HttpRequest::WAIT`] when nothing is said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Span>,
}

impl HttpRequest {
    pub const WAIT: Span = secs(30);

    /// What a field of the form it sends holds.
    pub fn field(&self, name: &str) -> Option<&str> {
        let Body::Form { fields, .. } = &self.body else { return None };
        fields.iter().find(|(own, _)| own == name).map(|(_, value)| value.as_str())
    }

    /// The file in a field of the form it sends.
    pub fn file(&self, field: &str) -> Option<&Media> {
        let Body::Form { files, .. } = &self.body else { return None };
        files.iter().find(|own| own.field == field).map(|own| &own.file)
    }
}

/// What a request sends. A clip's file is read and sent by the host and never enters the add-on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Body {
    #[default]
    None,
    Bytes(Blob),
    File(Media),
    /// `multipart/form-data`: fields by name, then files.
    Form {
        fields: Vec<(String, String)>,
        files: Vec<FormFile>,
    },
}

/// A file in a form ([`Body::Form`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FormFile {
    /// The field it fills.
    pub field: String,
    /// What the server is told it is called.
    pub name: String,
    pub file: Media,
}

/// Answers at any status; an error is only a request that got no answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    /// What a [`MediaOp`] made; gone when it is given back ([`MediaOp::GiveBack`]) or the add-on
    /// ends.
    Temp(String),
}

/// A clip on offer in the home network.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    /// Gives a [`Media::Temp`] back: nobody needs it any more, and the file goes. Nothing.
    GiveBack { name: String },
}

/// A track of a clip's sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Track {
    Game,
    Others,
    Microphone,
    /// One this version does not know yet.
    #[serde(other)]
    Newer,
}

/// Samples from -1 to 1, as little-endian 32-bit floats.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
#[serde(default)]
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
    /// user stops by hand is over: the add-on's next one starts with the next match or run of the
    /// game. When this run is over or another game is in front, it is refused as well; it never
    /// records another run.
    Record {
        run: RunId,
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
#[serde(default)]
pub struct Happened {
    /// One of the kinds the game declared.
    pub kind: String,
    pub at: Time,
    #[serde(skip_serializing_if = "is_default")]
    pub value: f64,
}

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

impl Op {
    /// Whether it sends a clip's video or picture off this PC.
    fn sends_clips(&self) -> bool {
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

    /// Every permission it needs; none for what each add-on may do. The address of a request is not
    /// among them: it is whole only when it is sent, and is looked at then
    /// ([`crate::package::reaches`]).
    ///
    /// `knows_user`: whether the add-on ever used a permission that
    /// [tells of the user](Permission::tells_of_user). Whatever it sends then may hold their voice
    /// or their keys, so each request needs what sending a clip needs.
    pub fn needs(&self, knows_user: bool) -> Vec<Permission> {
        let mut needs = match self {
            Self::SignIn(own) => {
                vec![internet(&own.page), internet(&own.tokens), internet(&own.ends)]
            }
            Self::LeadOn { page: Some(page), .. } => vec![internet(page)],
            _ => self.needs_one().into_iter().collect(),
        };
        let goes_out =
            matches!(self, Self::Http(_) | Self::SignIn(_) | Self::LeadOn { page: Some(_), .. });
        let goes_out = goes_out || self.opens_address().is_some();
        if self.sends_clips() || goes_out && knows_user {
            needs.push(Permission::SendClips);
        }
        needs
    }

    /// The address it opens in the browser, at once or with the button of a notice.
    pub fn opens_address(&self) -> Option<&str> {
        match self {
            Self::Open(Target::Url(address))
            | Self::Tell { opens: Some(Target::Url(address)), .. } => Some(address),
            _ => None,
        }
    }

    fn needs_one(&self) -> Option<Permission> {
        match self {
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
            Self::Media(MediaOp::ReadSound { .. } | MediaOp::WriteSound { .. }) => {
                Some(Permission::Sound)
            }
            Self::Recorder(RecorderOp::Now { .. } | RecorderOp::Moments(_)) => {
                Some(Permission::Game)
            }
            Self::Recorder(_) => Some(Permission::Record),
            Self::Storage(_) => Some(Permission::Storage),
            _ => None,
        }
    }
}

/// The permission to reach the host of `url`; for what is no address, one nobody has.
fn internet(url: &str) -> Permission {
    Permission::Internet(host_of(url).unwrap_or_default())
}

/// The host of a whole address in small letters, without its port. `None` for a text that two
/// programs could read as two hosts, and for an address whose host is still a secret's name.
pub fn host_of(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let place = rest.split(['/', '?', '#']).next()?;
    let (host, port) = place.split_once(':').unwrap_or((place, "443"));
    let host = host.to_ascii_lowercase();
    (is_host(&host) && port.parse::<u16>().is_ok()).then_some(host)
}

/// The origin of a whole address in the one way it is written here: `https://example.com`, with the
/// port only where it is not the usual one. `None` where [`host_of`] finds no host, and for what is
/// neither `https` nor `http`.
pub fn origin_of(url: &str) -> Option<String> {
    let host = host_of(url)?;
    let (scheme, rest) = url.split_once("://")?;
    let (scheme, usual) = match scheme.to_ascii_lowercase().as_str() {
        "https" => ("https", 443),
        "http" => ("http", 80),
        _ => return None,
    };
    let place = rest.split(['/', '?', '#']).next()?;
    let port = place.split_once(':').map_or(Ok(usual), |(_, port)| port.parse::<u16>()).ok()?;
    let port = if port == usual { String::new() } else { format!(":{port}") };
    Some(format!("{scheme}://{host}{port}"))
}

/// How the user signs in to a service: in the browser, with OAuth 2 and PKCE. Backspin keeps the
/// tokens, renews them, and puts the one of the hour into a request that names the secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SignIn {
    /// The secret the sign-in is kept as.
    pub secret: String,
    /// The page the browser opens.
    pub page: String,
    /// Where the tokens come from, and where they end.
    pub tokens: String,
    pub ends: String,
    /// The app's id at the service.
    pub client: String,
    pub scope: String,
    /// Once the user signed in, the browser waits some seconds for [`Op::LeadOn`].
    #[serde(skip_serializing_if = "is_default")]
    pub leads_on: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_is_read_only_where_nobody_could_read_another() {
        for (url, host) in [
            ("https://Discord.com/api?x=1", Some("discord.com")),
            ("https://127.0.0.1:2999/x", Some("127.0.0.1")),
            ("https://a.net?@evil.net", Some("a.net")),
            (r"https://evil.net\@discord.com", None),
            ("https://discord.com@evil.net/", None),
            ("https://discord.com./", None),
            ("https://[::1]:8080/", None),
            ("{webhook}", None),
            ("discord.com", None),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
    }

    #[test]
    fn an_origin_is_written_in_one_way() {
        for (url, origin) in [
            ("https://Lamp.example.com:443/hook?x=1", Some("https://lamp.example.com")),
            ("HTTP://homeassistant.local:8123/api", Some("http://homeassistant.local:8123")),
            ("http://192.168.0.7:80", Some("http://192.168.0.7")),
            ("https://nas.local:80/", Some("https://nas.local:80")),
            ("https://nas.local@evil.net/", None),
            ("ftp://nas.local/", None),
            ("nas.local", None),
        ] {
            assert_eq!(origin_of(url).as_deref(), origin, "{url}");
        }
    }

    #[test]
    fn a_sign_in_needs_the_host_of_each_of_its_addresses() {
        let sign_in = Op::SignIn(SignIn {
            page: "https://a.net/in".to_owned(),
            tokens: "https://b.net/token".to_owned(),
            ends: "https://c.net/out".to_owned(),
            ..SignIn::default()
        });
        let hosts = ["a.net", "b.net", "c.net"];
        assert_eq!(sign_in.needs(false), hosts.map(|host| Permission::Internet(host.to_owned())));
    }

    #[test]
    fn an_add_on_that_heard_the_user_needs_for_every_request_what_a_clip_needs() {
        let (clip, track) = (ClipId(1), Track::Microphone);
        let sound = Op::Media(MediaOp::ReadSound { clip, track, from: 0, count: 1 });
        assert_eq!(sound.needs(false), [Permission::Sound]);
        assert!(Permission::Sound.tells_of_user() && Permission::Input.tells_of_user());

        let url = "https://a.net/{token}?said=hello".to_owned();
        let request = Op::Http(HttpRequest { url, ..HttpRequest::default() });
        assert_eq!(request.needs(false), []);
        assert_eq!(request.needs(true), [Permission::SendClips]);
        let page = Op::Open(Target::Url("https://a.net/?said=hello".to_owned()));
        assert_eq!(page.needs(false), []);
        assert_eq!(page.needs(true), [Permission::SendClips]);
        assert_eq!(Op::Sleep(Span(1)).needs(true), []);
    }
}
