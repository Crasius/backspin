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

mod links;
mod signs;
mod state;

use serde::{Deserialize, Serialize};

use crate::clip::ClipId;
use crate::is_default;
pub use links::{ComesTo, Making, MakingStep, Plays, Published, Quality};
pub use signs::{
    Begin, Begun, HeldPart, ObjectAddress, PartAddress, ReadAddress, SIGNS, Stored, WhichParts,
};
pub use state::{
    Bringing, Brought, Check, Details, Doing, Failed, Found, Speed, SpeedTest, StorageState, Upload,
};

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
    /// Who signs in there.
    pub user: String,
    /// The secret with the password; empty for whoever Windows knows. Once it is named the clips
    /// wait for the user and the password when one is missing.
    pub password: String,
}

impl Folder {
    /// Whether the user signs in with a name and a password of their own, there or not.
    pub fn signs_in(&self) -> bool {
        !self.password.is_empty()
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::{Permission, Setup, Wish};
    use crate::place::{Contribution, Place};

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
