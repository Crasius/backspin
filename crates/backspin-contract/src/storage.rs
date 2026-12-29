//! A storage: a place that keeps clips elsewhere, a bucket, a folder in the network, a service.
//!
//! **The add-on says where it is, Backspin does the rest.** It adds [`crate::place::Place::Storage`]
//! and answers it with a [`Storage`]: where the clips go ([`Target`]), which ones and when
//! ([`Rules`]), and how much of the user's line they may take ([`Line`]). Whenever that changes it
//! answers again, like any view. Backspin keeps the last answer, so clips go up while the add-on
//! rests; it sends, checks, resumes, waits for games, plays clips from there, brings them back and
//! puts the entries into a clip's menu.
//!
//! **Never a byte, never a key.** The add-on names its secrets, which Windows keeps
//! ([`crate::op::Op::SetSecret`], [`crate::op::Op::SignIn`]), and what it can do is a
//! [`StorageOp`]: to look, to pause, to try again. How it goes is the answer to
//! [`crate::op::Question::Storage`], a [`StorageState`].
//!
//! **Addresses signed by somebody else** ([`Signed`]). A service that hands out an address for each
//! piece of a file has an add-on that talks to it: the add-on provides [`SIGNS`], and Backspin asks
//! it where to send and where to read, and moves the bytes itself.

use serde::{Deserialize, Serialize};

use crate::clip::{ClipId, Span};
use crate::is_default;

/// Where the clips go, which ones, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Storage {
    /// What the user reads on a clip and in its menu: `Move to NAS`.
    pub name: String,
    pub target: Target,
    #[serde(default)]
    pub rules: Rules,
    /// The user's line, for a place beyond it. Without one the place is at home: one clip goes at a
    /// time and no gate of the line holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Line>,
    /// Why no clip can go there now, in the user's words: `Sign in first`. Those that lie there
    /// still play.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<String>,
    /// The space of a place that has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    /// Files of a [`Signed`] place that a public link plays or shows. A clip's copy stays there
    /// while one of its files is named here, also when its video comes back to this PC, and a file
    /// that [`StorageOp::Publish`] made goes once it is named here no more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keeps: Vec<String>,
}

impl Storage {
    /// One at home, with the shipped rules; what else it says is set after.
    pub fn new(name: impl Into<String>, target: impl Into<Target>) -> Self {
        let (name, target) = (name.into(), target.into());
        Self {
            name,
            target,
            rules: Rules::default(),
            line: None,
            closed: None,
            space: None,
            keeps: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    S3(S3),
    Folder(Folder),
    Signed(Signed),
}

impl From<S3> for Target {
    fn from(own: S3) -> Self {
        Self::S3(own)
    }
}

impl From<Folder> for Target {
    fn from(own: Folder) -> Self {
        Self::Folder(own)
    }
}

impl From<Signed> for Target {
    fn from(own: Signed) -> Self {
        Self::Signed(own)
    }
}

/// A bucket of any S3-compatible service.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct S3 {
    /// `https://s3.example.com`; plain `http` only to this PC.
    pub endpoint: String,
    /// Empty: the one the endpoint names.
    pub region: String,
    pub bucket: String,
    /// The folder in the bucket; empty is its root.
    pub folder: String,
    /// Whether the bucket stands in front of the endpoint's name instead of behind it.
    pub is_bucket_in_host: bool,
    /// The secrets with the two halves of the key.
    pub key_id: String,
    pub key: String,
}

/// A folder of a NAS or of another PC.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    /// `\\nas\clips`, or a folder of a drive.
    pub path: String,
    /// Who signs in there; empty for whoever Windows knows.
    pub user: String,
    /// The secret with the password.
    pub password: String,
}

/// A place whose addresses this add-on hands out ([`SIGNS`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signed {
    /// Whose place it is, by a name that stays: letters, digits, `-` and `_`. A clip knows its copy
    /// under it, so the copies of another account are not taken for this one's.
    pub account: String,
}

/// Which clips go by themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a switch of its own on the page")]
pub struct Rules {
    /// Once they are this old, in days.
    pub after_days: u32,
    /// The clips a game's moments made.
    pub auto_clips: bool,
    /// The user's own, and what was made from clips.
    pub own_clips: bool,
    pub recordings: bool,
    /// Whether a clip's video leaves this PC once its copy is checked. It then plays from there.
    pub frees_space: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            after_days: 30,
            auto_clips: true,
            own_clips: true,
            recordings: false,
            frees_space: false,
        }
    }
}

/// How the clips may use the user's line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// The most they take, in Mbit/s.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most: Option<u32>,
    /// How fast it is, in Mbit/s, when the user knows it better than the test.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    /// Also over a connection that is paid by the megabyte.
    #[serde(skip_serializing_if = "is_default")]
    pub metered: bool,
    /// The time of day they may go in. None is always.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
}

/// A stretch of the day, in minutes from midnight; an end before the start is the next morning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hours {
    pub from: u16,
    pub to: u16,
}

/// How much is used, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    pub used: u64,
    pub limit: u64,
}

/// How it goes, for the add-on's own page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageState {
    pub doing: Doing,
    /// In the user's words: what holds the clips, or why it stopped.
    #[serde(skip_serializing_if = "is_default")]
    pub because: String,
    #[serde(skip_serializing_if = "is_default")]
    pub is_paused: bool,
    /// The last look at the place ([`StorageOp::Check`]).
    pub check: Check,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
    /// What the test of the line found, in Mbit/s.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u32>,
    /// Clips that lie there and are not in this library, as far as somebody looked
    /// ([`StorageOp::BringBack`]).
    #[serde(skip_serializing_if = "is_default")]
    pub missing: u32,
    /// Clips on their way into the library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bringing: Option<Bringing>,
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
    /// Why the last one did not, in the user's words.
    pub because: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Doing {
    /// There is no place yet, or it is not ready.
    #[default]
    NotReady,
    /// It looks which clips there are.
    Looking,
    /// Everything that is to go is there.
    UpToDate,
    Uploading,
    /// It tests how fast the line is, before the first clip.
    Testing,
    /// Something holds it that passes: a game, the hours, a busy line.
    Waiting,
    /// The place refused; it goes on when the user checks it or tries again.
    Stopped,
}

/// What a look at the place found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Check {
    #[default]
    None,
    Running,
    Passed {
        /// Whether files there can be deleted.
        can_delete: bool,
        /// What is free there, when it says so.
        free: Option<u64>,
    },
    /// Why not, in the user's words.
    Failed(String),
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
    /// How long it still takes, once that is known; below a minute it is no nearer than that.
    pub left: Option<Span>,
}

/// What an add-on can ask of its storage. Each needs [`crate::package::Permission::Storage`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StorageOp {
    /// Writes a small file there, reads it back and removes it. Nothing, or why it failed.
    Check,
    Pause(bool),
    /// Goes on after a refusal, and with what failed.
    TryAgain,
    /// Tests how fast the line is.
    Measure,
    /// Sends clips now, however old they are.
    Send(Vec<ClipId>),
    /// Puts every clip that lies there and is missing in this library into it: after a new Windows,
    /// or on a second PC. Its video stays there. How many
    /// ([`crate::answer::COUNT`]); a folder has no such list.
    BringBack,
    /// Brings what a public link to the clip plays to a [`Signed`] place, and answers with it
    /// ([`crate::answer::PUBLISHED`]). It plays in every browser: a clip that does lies there as it is, for another
    /// one a file is made. The progress is a part from 0 to 1. Name its files in
    /// [`Storage::keeps`] as long as the link lives.
    Publish {
        clip: ClipId,
        quality: Quality,
    },
    /// Gives up what [`StorageOp::Publish`] made for a link that did not come to be. A file that is
    /// not of its making stays.
    Discard(Vec<String>),
    /// The clips of this library whose copies these files are ([`crate::answer::CLIPS_OF`]).
    ClipsOf(Vec<String>),
}

/// What a public link plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    /// The picture as it was recorded, where browsers play it.
    #[default]
    Original,
    /// Smaller copies in H.264, by the app's own templates.
    High,
    Balanced,
    Small,
}

/// The files of a public link, by their names at the place, and what a browser has to know before
/// it loads the video.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Published {
    pub video: String,
    /// The picture that stands there before it plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// Pictures from start to end side by side in one file, and how many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    pub previews: u32,
    /// Whether the picture was encoded again and is not the one that was recorded.
    pub is_encoded: bool,
    pub length: Span,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// As a browser is asked for them: `avc1.640028, mp4a.40.2`.
    pub codecs: String,
}

impl Published {
    /// All its files, for [`Storage::keeps`].
    pub fn files(&self) -> Vec<String> {
        let pictures = [&self.picture, &self.preview].into_iter().flatten();
        std::iter::once(&self.video).chain(pictures).cloned().collect()
    }
}

/// The interface an add-on with a [`Signed`] target provides. Its methods; their arguments
/// travel as a list:
///
/// | Method | Takes | Answers |
/// |---|---|---|
/// | `begin` | [`Begin`] | [`Begun`] |
/// | `held` | the upload's name | `Vec<`[`HeldPart`]`>` |
/// | `parts` | [`WhichParts`] | `Vec<`[`PartAddress`]`>` |
/// | `finish` | the upload's name | [`Stored`] |
/// | `give_up` | the upload's name | nothing |
/// | `ended` | nothing | `Vec<String>`: uploads whose time ran out and that still take space |
/// | `read` | the object's name | [`ReadAddress`] |
/// | `reads` | `Vec<String>`: objects' names | `Vec<`[`ObjectAddress`]`>`, of the small ones |
/// | `list` | nothing | `Vec<`[`Stored`]`>` |
/// | `delete` | the object's name | nothing |
///
/// What the service does not have is [`crate::op::FaultKind::Missing`], what does not fit is
/// [`crate::op::FaultKind::Full`], what may work later is [`crate::op::FaultKind::Busy`].
pub const SIGNS: &str = "backspin.signs/1";

/// A file that is to go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begin {
    /// `Counter-Strike 2/Ace.mp4`.
    pub name: String,
    pub bytes: u64,
    /// The size of every part but the last.
    pub part_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begun {
    /// The upload's name; the object's too once it is finished.
    pub upload: String,
    pub parts: u32,
}

/// A part that arrived before the upload was interrupted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldPart {
    pub number: u32,
    pub bytes: u64,
    pub etag: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhichParts {
    pub upload: String,
    /// From 1.
    pub numbers: Vec<u32>,
}

/// Where a part goes with `PUT`. It must lead to a host the add-on may reach.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartAddress {
    pub number: u32,
    pub bytes: u64,
    pub url: String,
    /// How long it holds.
    pub holds: Span,
}

/// A file that lies there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub object: String,
    /// What it was sent as.
    #[serde(default)]
    pub name: String,
    pub bytes: u64,
    pub etag: String,
    /// When, in milliseconds since 1970; zero when nobody knows.
    #[serde(default)]
    pub at: i64,
}

/// Where a file is read from, in ranges.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadAddress {
    pub url: String,
    pub bytes: u64,
    pub etag: String,
    pub holds: Span,
}

/// Where one of many small files is read from, whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectAddress {
    pub object: String,
    pub address: ReadAddress,
}

/// Without the address: whoever has it can write the file.
impl std::fmt::Debug for PartAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartAddress").field("number", &self.number).finish_non_exhaustive()
    }
}

/// Without the address: whoever has it can read the file.
impl std::fmt::Debug for ReadAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadAddress").field("bytes", &self.bytes).finish_non_exhaustive()
    }
}

/// How the user signs in to a service: in the browser, with OAuth 2 and PKCE. Backspin keeps the
/// tokens, renews them, and puts the one of the hour into a request that names the secret.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{Permission, Setup, Wish};
    use crate::place::{Contribution, Place};

    #[test]
    fn an_address_never_stands_in_a_log() {
        let url = "https://store.example/a?signature=secret".to_owned();
        let part = PartAddress { number: 3, url: url.clone(), ..Default::default() };
        let read = ReadAddress { url, ..Default::default() };
        assert!(!format!("{part:?} {read:?}").contains("secret"));
    }

    #[test]
    fn a_storage_is_refused_until_the_user_is_told_what_it_does() {
        let mut setup = Setup {
            contributions: vec![Contribution::new("nas", Place::Storage, "NAS")],
            ..Default::default()
        };
        assert_eq!(setup.problems().len(), 1);
        let reason = "Copies your clips to the folder you pick".to_owned();
        setup.permissions.push(Wish { permission: Permission::Storage, reason });
        assert_eq!(setup.problems(), [""; 0]);
    }
}
