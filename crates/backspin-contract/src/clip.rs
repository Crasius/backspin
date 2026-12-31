//! A clip as an add-on sees it.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::op::Track;
use crate::view::{Icon, Tone};
use crate::{Blob, is_default};

/// A clip's id: its 128 bits; 32 hex digits where people read it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ClipId(pub u128);

impl ClipId {
    /// The made-up clip the app shows a layer with while there is none: its input is a few seconds
    /// that begin again without a seam ([`crate::input`]). It is in no library.
    pub const SAMPLE: Self = Self(u128::MAX);
}

impl fmt::Display for ClipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl fmt::Debug for ClipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ClipId({self})")
    }
}

impl From<&Clip> for ClipId {
    fn from(clip: &Clip) -> Self {
        clip.id
    }
}

impl std::str::FromStr for ClipId {
    type Err = std::num::ParseIntError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        u128::from_str_radix(text, 16).map(Self)
    }
}

impl Serialize for ClipId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            serializer.collect_str(self)
        } else {
            serializer.serialize_bytes(&self.0.to_be_bytes())
        }
    }
}

impl<'de> Deserialize<'de> for ClipId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl serde::de::Visitor<'_> for Read {
            type Value = ClipId;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a clip's id")
            }
            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<ClipId, E> {
                let id = bytes.try_into().map_err(|_| E::invalid_length(bytes.len(), &self))?;
                Ok(ClipId(u128::from_be_bytes(id)))
            }
        }
        if deserializer.is_human_readable() {
            let text = String::deserialize(deserializer)?;
            return text.parse().map_err(serde::de::Error::custom);
        }
        deserializer.deserialize_bytes(Read)
    }
}

/// A point in time: milliseconds since the Unix epoch.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Time(pub i64);

/// A length of time, or a place in a clip: milliseconds.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Span(pub i64);

impl Time {
    /// Milliseconds since the Unix epoch, as most web services write a time.
    pub const fn millis(self) -> i64 {
        self.0
    }

    /// Whole seconds since the Unix epoch.
    pub const fn secs(self) -> i64 {
        self.0.div_euclid(1000)
    }
}

impl Span {
    pub const fn millis(self) -> i64 {
        self.0
    }

    #[expect(clippy::cast_precision_loss, reason = "a clip is far shorter than 2^52 ms")]
    pub fn secs(self) -> f64 {
        self.0 as f64 / 1000.0
    }
}

/// `count` seconds.
pub const fn secs(count: i64) -> Span {
    Span(count * 1000)
}

/// `count` minutes.
pub const fn mins(count: i64) -> Span {
    secs(count * 60)
}

/// `count` hours.
pub const fn hours(count: i64) -> Span {
    mins(count * 60)
}

/// `count` milliseconds.
pub const fn millis(count: i64) -> Span {
    Span(count)
}

impl std::ops::Add for Span {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

impl std::ops::Sub for Span {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }
}

impl std::ops::Add<Span> for Time {
    type Output = Self;
    fn add(self, span: Span) -> Self {
        Self(self.0 + span.0)
    }
}

impl std::ops::Sub<Span> for Time {
    type Output = Self;
    fn sub(self, span: Span) -> Self {
        Self(self.0 - span.0)
    }
}

impl std::ops::Sub for Time {
    type Output = Span;
    fn sub(self, other: Self) -> Span {
        Span(self.0 - other.0)
    }
}

impl std::iter::Sum for Span {
    fn sum<I: Iterator<Item = Self>>(spans: I) -> Self {
        Self(spans.map(|span| span.0).sum())
    }
}

/// `1:05`, `1:02:03`.
impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secs = self.0.max(0) / 1000;
        let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
        if hours > 0 {
            write!(f, "{hours}:{minutes:02}:{seconds:02}")
        } else {
            write!(f, "{minutes}:{seconds:02}")
        }
    }
}

/// How a clip came to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Origin {
    /// The user pressed the key.
    #[default]
    Hotkey,
    /// A game's moments made it.
    Auto,
    /// A long recording.
    Recording,
    /// Made from other clips: an export, a highlights video.
    Export,
    /// In a way this version does not know yet.
    #[serde(other)]
    Newer,
}

/// One clip of the library. It is a copy of what was true when the add-on was told; what
/// changes it goes through the methods the SDK adds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    pub id: ClipId,
    /// The game's id (`league-of-legends`); empty for a clip of no game.
    pub game: String,
    pub game_name: String,
    pub title: String,
    /// When its first picture was taken.
    pub created: Time,
    pub length: Span,
    pub origin: Origin,
    #[serde(skip_serializing_if = "is_default")]
    pub favourite: bool,
    /// The size of its file.
    pub bytes: u64,
    /// Whether its video lies on this PC; a clip moved to a storage does not.
    pub is_here: bool,
    /// The tracks of its sound.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<Track>,
    /// Whether a storage has a copy of it.
    #[serde(skip_serializing_if = "is_default")]
    pub has_copy: bool,
    /// What the game said of its session, each under the game's own name for it: `map`: `Mirage`.
    /// Backspin carries the words and gives none a meaning.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub session: BTreeMap<String, String>,
    /// The words the user or an add-on put on it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// What happens in it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moments: Vec<Moment>,
    /// What add-ons know about it, by `<add-on>/<name>`. Backspin keeps these and never reads
    /// them; the SDK reads one as its type (`clip.fact::<T>()`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, Blob>,
}

/// Something that happens at a time in a clip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Moment {
    /// The kind, in the words of whoever found it (`kill`, `highscore`).
    pub kind: String,
    /// The kinds it is as well: a `headshot` counts as a `kill` ([`Moment::is`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub counts_as: Vec<String>,
    /// What the user reads: `Triple kill`.
    pub label: String,
    /// How many of them it stands for, when it sums up others: a streak of three kills is one
    /// moment with 3. Zero for what is just itself.
    #[serde(skip_serializing_if = "is_default")]
    pub count: u32,
    pub at: Span,
    /// How long it goes on; zero for a point.
    #[serde(skip_serializing_if = "is_default")]
    pub length: Span,
    /// How much it matters against the others, 0 to 100: where little fits, the heavier ones stay.
    #[serde(skip_serializing_if = "is_default")]
    pub weight: u8,
    /// Its sign. A clip's own moments come with the one they have on the timeline, which has a
    /// colour of its own while the tone is neutral.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "is_default")]
    pub tone: Tone,
}

/// What the clips of the library are described by, in the user's language.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Described {
    /// Every kind of moment they know, those of the newest clip first.
    pub kinds: Vec<MomentKind>,
    /// The values of [`Clip::session`] the user reads in other words than the file has.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub session: Vec<SessionWords>,
}

/// The words of a kind of moment ([`Moment::kind`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct MomentKind {
    pub id: String,
    /// `Kill`
    pub one: String,
    /// `Kills`
    pub many: String,
    /// It sums up others ([`Moment::count`]) and is no moment by itself.
    #[serde(skip_serializing_if = "is_default")]
    pub is_sum: bool,
}

/// What the user reads for a value of [`Clip::session`]: `Wettkampf` for the `mode`
/// `Competitive`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionWords {
    pub name: String,
    pub value: String,
    pub words: String,
}

impl Moment {
    /// Whether it is of this kind or counts as it: a `headshot` is a `kill`.
    pub fn is(&self, kind: &str) -> bool {
        self.kind == kind || self.counts_as.iter().any(|own| own == kind)
    }
}
