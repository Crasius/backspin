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
//! ([`crate::op::Op::AskSecret`], [`crate::op::Op::SignIn`]), and what it can do is a
//! [`StorageOp`]: to look, to pause, to try again. How it goes is the answer to
//! [`crate::op::Question::Storage`], a [`StorageState`].
//!
//! **Addresses signed by somebody else** ([`Signed`]). A service that hands out an address for each
//! piece of a file has an add-on that talks to it: the add-on provides [`SIGNS`], and Backspin asks
//! it where to send and where to read, and moves the bytes itself.

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipId, Span, Time};
use crate::is_default;

/// The generation of this module alone. A storage says in its package which one it was built with
/// ([`crate::package::Setup::storage`]), so a change here leaves every other add-on as it is.
pub const STORAGE: u32 = 2;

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
    /// The same in two or three words, for the card of a clip that waits for it: `Waits: sign in`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub waits: String,
    /// Why not even the clips that lie there can be used now, in the user's words: `Sign in to use
    /// this clip.` Whoever plays one or brings it back reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<String>,
    /// The space of a place that has a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    /// How much of the clips that play from there stays on this PC, in bytes; without one the app's
    /// own measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache: Option<u64>,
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
            waits: String::new(),
            away: None,
            space: None,
            cache: None,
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
    /// Once they are this old.
    pub after: Age,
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
            after: Age::default(),
            auto_clips: true,
            own_clips: true,
            recordings: false,
            frees_space: false,
        }
    }
}

/// How old a clip is when it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Age {
    pub count: u32,
    pub unit: AgeUnit,
}

/// A month.
impl Default for Age {
    fn default() -> Self {
        Self { count: 1, unit: AgeUnit::Months }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgeUnit {
    Days,
    Weeks,
    /// Of thirty days.
    #[default]
    Months,
}

impl AgeUnit {
    pub const ALL: [Self; 3] = [Self::Days, Self::Weeks, Self::Months];

    /// The most the app counts in it: ten years.
    pub const fn most(self) -> u32 {
        match self {
            Self::Days => 3650,
            Self::Weeks => 520,
            Self::Months => 120,
        }
    }
}

/// How the clips may use the user's line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    /// The most they take, in bits a second.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub most: Option<u64>,
    /// How fast it is, in bits a second, when the user knows it better than the test.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<u64>,
    /// Also over a connection that is paid by the megabyte.
    #[serde(skip_serializing_if = "is_default")]
    pub metered: bool,
    /// When they may go, at most [`Line::HOURS`] of them; none is always.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hours: Vec<Hours>,
}

impl Line {
    /// The slowest and the fastest a line can be, in bits a second.
    pub const SPEED: (u64, u64) = (1_000_000, 4_000_000_000);
    /// The speed the app goes by before it was tested.
    pub const UNKNOWN: u64 = 100_000_000;
    /// How much of the line must be free, in percent, for a clip to go.
    pub const FREE: u32 = 80;
    /// The most stretches a week can have.
    pub const HOURS: usize = 8;
}

/// A stretch of some days, in minutes from midnight; an end before the start is the next morning,
/// and an end at the start the whole day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hours {
    /// The days it begins on.
    pub days: Days,
    pub from: u16,
    pub to: u16,
}

/// Days of the week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Days(u8);

/// Every day.
impl Default for Days {
    fn default() -> Self {
        Self::EVERY
    }
}

impl Days {
    pub const EVERY: Self = Self(0x7f);
    pub const WEEKDAYS: Self = Self(0x1f);
    pub const WEEKENDS: Self = Self(0x60);

    /// These days, by their place in the week: 0 is Monday.
    pub fn of(days: impl IntoIterator<Item = u8>) -> Self {
        Self(days.into_iter().filter(|day| *day < 7).fold(0, |bits, day| bits | 1 << day))
    }

    /// Whether the day is one of them; 0 is Monday.
    pub const fn has(self, day: u8) -> bool {
        day < 7 && self.0 & (1 << day) != 0
    }
}

/// How much is used, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Space {
    pub used: u64,
    pub limit: u64,
    /// What does not fit is held back only by uploads that ran out of time, which goes by itself:
    /// the app does not call the place full.
    #[serde(skip_serializing_if = "is_default")]
    pub is_held: bool,
}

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
    /// The last look at the place ([`StorageOp::Check`]).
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
    /// How often [`StorageOp::TryAgain`] was taken: a page that asked knows by it that it was heard.
    #[serde(skip_serializing_if = "is_default")]
    pub tries: u32,
    #[serde(skip_serializing_if = "is_default")]
    pub speed: Speed,
    /// Clips that lie there and are not in this library, as far as somebody looked
    /// ([`StorageOp::BringBack`]).
    #[serde(skip_serializing_if = "is_default")]
    pub missing: u32,
    /// Clips on their way into the library.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bringing: Option<Bringing>,
    /// What the last [`StorageOp::BringBack`] came to, while Backspin runs. A look at a [`Signed`]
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
    /// How often [`StorageOp::Measure`] was taken, and how many tests found something.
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

/// What an add-on can ask of its storage. Each needs [`crate::package::Permission::Storage`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StorageOp {
    /// The user looks at the page: the figures are wanted now, also while something holds the clips,
    /// and at a [`Signed`] place what is missing here.
    Show,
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
    /// one a file is made. On the way it says how far it is ([`crate::answer::MAKING`]). Name its
    /// files in [`Storage::keeps`] as long as the link lives.
    Publish {
        clip: ClipId,
        quality: Quality,
    },
    /// Gives up what [`StorageOp::Publish`] made for a link that did not come to be. A file that is
    /// not of its making stays.
    Discard(Vec<String>),
    /// The files of a [`Signed`] place may have been deleted there, as when a plan ended: the copies
    /// whose file its list names no more leave the clips. It is done while the storage is closed too.
    /// Nothing, or why nobody could tell; then every copy stays.
    Recheck,
    /// How many clips of this library have their video nowhere else ([`crate::answer::COUNT`]).
    OnlyThere,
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

/// How far the files of a public link are.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Making {
    pub does: MakingStep,
    /// Which step this is, from 1.
    pub at: u8,
    /// All of them, with the last one: the add-on makes the link of the files.
    pub of: u8,
    /// How much of the step is done, 0 to 1.
    pub part: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MakingStep {
    /// The clip comes from the place, where alone its video lies.
    Downloading,
    /// A file is made with the same picture.
    Preparing,
    /// The picture is encoded again.
    Encoding,
    Uploading,
    /// The clip goes up itself, as one the user asked for, and it waits or failed: the app says so
    /// on its card, so the add-on says nothing there.
    Held,
    /// The video is there, and only the page's pictures still go up: the last step, in which the
    /// add-on makes the link as soon as it has the files.
    Linking,
    /// What this version does not know yet.
    #[serde(other)]
    Newer,
}

/// What public links to a clip play, before one is made.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plays {
    /// Whether its video is within reach: on this PC, or whole at the place.
    pub is_reached: bool,
    /// What each quality comes to.
    pub comes_to: ComesTo,
    /// A name for what add-ons draw over the clip, which is part of the picture. Another name is
    /// another picture; empty while nothing is drawn.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub layers: String,
    /// The clip with its words in English, for a page everybody reads.
    pub in_english: Clip,
}

/// What each [`Quality`] of a clip comes to, as the app writes it: `1080p60 · 12 MB`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComesTo {
    pub original: String,
    pub high: String,
    pub balanced: String,
    pub small: String,
}

impl ComesTo {
    pub fn of(&self, quality: Quality) -> &str {
        match quality {
            Quality::Original => &self.original,
            Quality::High => &self.high,
            Quality::Balanced => &self.balanced,
            Quality::Small => &self.small,
        }
    }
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
#[serde(default)]
pub struct Begin {
    /// `Counter-Strike 2/Ace.mp4`.
    pub name: String,
    pub bytes: u64,
    /// The size of every part but the last.
    pub part_bytes: u64,
    /// The speed test, which is given up instead of finished: that it does not fit is no news about
    /// the space.
    #[serde(skip_serializing_if = "is_default")]
    pub is_test: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Begun {
    /// The upload's name; the object's too once it is finished.
    pub upload: String,
    pub parts: u32,
}

/// A part that arrived before the upload was interrupted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeldPart {
    pub number: u32,
    pub bytes: u64,
    pub etag: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhichParts {
    pub upload: String,
    /// From 1.
    pub numbers: Vec<u32>,
}

/// Where a part goes with `PUT`. It must lead to a host the add-on may reach.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartAddress {
    pub number: u32,
    pub bytes: u64,
    pub url: String,
    /// How long it holds.
    pub holds: Span,
}

/// A file that lies there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub object: String,
    /// What it was sent as.
    pub name: String,
    pub bytes: u64,
    pub etag: String,
    /// When, in milliseconds since 1970; zero when nobody knows.
    pub at: i64,
}

/// Where a file is read from, in ranges.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadAddress {
    pub url: String,
    pub bytes: u64,
    pub etag: String,
    pub holds: Span,
}

/// Where one of many small files is read from, whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
            storage: STORAGE,
            ..Default::default()
        };
        assert_eq!(setup.problems().len(), 1);
        let reason = "Copies your clips to the folder you pick".to_owned();
        setup.permissions.push(Wish { permission: Permission::Storage, reason });
        assert_eq!(setup.problems(), [""; 0]);
    }
}
