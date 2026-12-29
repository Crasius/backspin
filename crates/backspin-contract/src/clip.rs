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
        if deserializer.is_human_readable() {
            let text = String::deserialize(deserializer)?;
            return text.parse().map_err(serde::de::Error::custom);
        }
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
        deserializer.deserialize_bytes(Read)
    }
}

/// A point in time: milliseconds since the Unix epoch.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Time(pub i64);

/// A point in time as the clock on the user's wall shows it.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Local {
    pub year: i32,
    /// 1 to 12.
    pub month: u8,
    /// 1 to 31.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl Local {
    /// The days since 1 January 1970, to tell how far two days lie from each other.
    pub fn days(self) -> i64 {
        // Howard Hinnant's `days_from_civil`: the year begins in March, so a leap day is its last.
        let (month, day) = (i64::from(self.month), i64::from(self.day));
        let year = i64::from(self.year) - i64::from(month <= 2);
        let (era, year_of_era) = (year.div_euclid(400), year.rem_euclid(400));
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        era * 146_097 + day_of_era - 719_468
    }

    /// The wall clock at `time` where it is `ahead` of UTC.
    pub fn of(time: Time, ahead: Span) -> Self {
        let minutes = (time.0 + ahead.0).div_euclid(60_000);
        let (days, minute) = (minutes.div_euclid(1440) + 719_468, minutes.rem_euclid(1440));
        // `civil_from_days`, the way back.
        let day_of_era = days.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let from_march = (5 * day_of_year + 2) / 153;
        let month = if from_march < 10 { from_march + 3 } else { from_march - 9 };
        let year = year_of_era + days.div_euclid(146_097) * 400 + i64::from(month <= 2);
        let small = |value: i64| u8::try_from(value).unwrap_or_default();
        Self {
            year: i32::try_from(year).unwrap_or_default(),
            month: small(month),
            day: small(day_of_year - (153 * from_march + 2) / 5 + 1),
            hour: small(minute / 60),
            minute: small(minute % 60),
        }
    }
}

/// A length of time, or a place in a clip: milliseconds.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Span(pub i64);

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

/// The fact under which a clip says in which collections the user put it before collections
/// became an add-on: the list of their ids, 32 hex digits each. Backspin reads it from the clip's
/// own file and never writes it.
pub const EARLIER_COLLECTIONS: &str = "backspin/collections";

/// How a clip came to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
}

/// One clip of the library. It is a copy of what was true when the add-on was told; what
/// changes it goes through the methods the SDK adds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    /// The game's id (`league-of-legends`); empty for a clip of no game.
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub game_name: String,
    #[serde(default)]
    pub title: String,
    /// What the game said was played, in its own words; empty where it says none: the mode
    /// (`Deathmatch`), the map (`de_mirage`), the scenario of an aim trainer.
    #[serde(default, skip_serializing_if = "is_default")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub map: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub scenario: String,
    /// When its first picture was taken.
    #[serde(default)]
    pub created: Time,
    #[serde(default)]
    pub length: Span,
    #[serde(default)]
    pub origin: Origin,
    #[serde(default, skip_serializing_if = "is_default")]
    pub favourite: bool,
    /// The size of its file.
    #[serde(default)]
    pub bytes: u64,
    /// Whether its video lies on this PC; a clip moved to a storage does not.
    #[serde(default)]
    pub is_here: bool,
    /// The tracks of its sound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracks: Vec<Track>,
    /// Whether a storage has a copy of it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub has_copy: bool,
    /// What the game said of its session, each in the game's own word: `mode`, `map`, `scenario`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub session: BTreeMap<String, String>,
    /// The words the user or an add-on put on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// What happens in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moments: Vec<Moment>,
    /// What add-ons know about it, by `<add-on>/<name>`. Backspin keeps these and never reads
    /// them; the SDK reads one as its type (`clip.fact::<T>()`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, Blob>,
}

/// Something that happens at a time in a clip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// The kind, in the words of whoever found it (`kill`, `highscore`).
    pub kind: String,
    /// The kinds it is as well: a `headshot` counts as a `kill` ([`Moment::is`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counts_as: Vec<String>,
    /// What the user reads: `Triple kill`.
    #[serde(default)]
    pub label: String,
    /// How many of them it stands for, when it sums up others: a streak of three kills is one
    /// moment with 3. Zero for what is just itself.
    #[serde(default, skip_serializing_if = "is_default")]
    pub count: u32,
    pub at: Span,
    /// How long it goes on; zero for a point.
    #[serde(default, skip_serializing_if = "is_default")]
    pub length: Span,
    /// How much it matters against the others, 0 to 100: where little fits, the heavier ones stay.
    #[serde(default, skip_serializing_if = "is_default")]
    pub weight: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub tone: Tone,
}

impl Moment {
    /// Whether it is of this kind or counts as it: a `headshot` is a `kill`.
    pub fn is(&self, kind: &str) -> bool {
        self.kind == kind || self.counts_as.iter().any(|own| own == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_clock_is_right_over_leap_days_and_before_1970() {
        let read = |time: i64, ahead: i64| {
            let local = Local::of(Time(time), mins(ahead));
            assert_eq!(local.days(), (time + ahead * 60_000).div_euclid(86_400_000), "the way back");
            (local.year, local.month, local.day, local.hour, local.minute)
        };
        assert_eq!(read(0, 0), (1970, 1, 1, 0, 0));
        assert_eq!(read(-60_000, 0), (1969, 12, 31, 23, 59));
        assert_eq!(read(1_709_164_800_000, 0), (2024, 2, 29, 0, 0));
        assert_eq!(read(1_798_671_540_000, 0), (2026, 12, 30, 22, 59));
        assert_eq!(read(1_798_671_540_000, 60), (2026, 12, 30, 23, 59));
        assert_eq!(read(1_798_671_540_000, 120), (2026, 12, 31, 0, 59));
    }
}
