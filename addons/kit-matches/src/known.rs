//! What is known of a match: plain data, its words in English (crate doc, In every language).

use backspin::contract::message::RunId;
use backspin::prelude::*;

/// Something with a face: a champion, an item, a map.
#[data]
#[derive(Default, Eq)]
pub struct Thing {
    /// Its name among the add-on's pictures (`champion-Ahri`), one per picture.
    pub key: String,
    /// What the user reads, as the game calls it.
    pub name: String,
}

impl Thing {
    pub fn new(key: impl Into<String>, name: impl Into<String>) -> Self {
        Self { key: key.into(), name: name.into() }
    }
}

/// How a match ended for the user.
#[data]
#[derive(Copy, Default, Eq)]
pub enum Outcome {
    /// It is over and nobody said how.
    #[default]
    Unknown,
    Running,
    Won,
    Lost,
    Draw,
    /// A place among several teams, from 1.
    Place {
        place: u8,
        won: bool,
    },
    /// It ended before it counted.
    Remake,
}

impl Outcome {
    /// Whether the game has said how it ended.
    pub fn is_told(self) -> bool {
        !matches!(self, Self::Unknown | Self::Running)
    }

    pub fn won(self) -> bool {
        matches!(self, Self::Won | Self::Place { won: true, .. })
    }

    pub fn lost(self) -> bool {
        matches!(self, Self::Lost | Self::Place { won: false, .. })
    }

    pub fn tone(self) -> Tone {
        match self {
            Self::Running => Tone::Accent,
            _ if self.won() => Tone::Good,
            _ if self.lost() => Tone::Bad,
            _ => Tone::Neutral,
        }
    }

    /// `Victory`, `3rd place`; `None` while nobody said.
    pub fn word(self) -> Option<String> {
        let word = match self {
            Self::Unknown => return None,
            Self::Running => t!("outcome.running"),
            Self::Won => t!("outcome.won"),
            Self::Lost => t!("outcome.lost"),
            Self::Draw => t!("outcome.draw"),
            Self::Remake => t!("outcome.remake"),
            Self::Place { place, .. } => return Some(t!("outcome.place", place)),
        };
        Some(word.to_owned())
    }
}

/// Kills, deaths and assists.
#[data]
#[derive(Copy, Default, Eq)]
pub struct Kda {
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
}

impl Kda {
    pub const fn new(kills: u32, deaths: u32, assists: u32) -> Self {
        Self { kills, deaths, assists }
    }
}

/// `12/3/9`.
impl std::fmt::Display for Kda {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}/{}", self.kills, self.deaths, self.assists)
    }
}

/// A number a game counts, with its name: `7.1`, `CS per minute`.
#[data]
#[derive(Default, Eq)]
pub struct Stat {
    pub value: String,
    pub label: String,
}

impl Stat {
    pub fn new(value: impl ToString, label: Text) -> Self {
        Self { value: value.to_string(), label: label.in_english().to_owned() }
    }

    /// Its value with the decimal sign of the user: `7.7` is `7,7` in German.
    pub(crate) fn shown(&self) -> String {
        let digits = self.value.trim_end_matches(|own: char| !own.is_ascii_digit());
        let unit = self.value.get(digits.len()..).unwrap_or_default();
        let places = digits.split_once('.').map(|(_, own)| own.len());
        match (places, digits.parse()) {
            (Some(places), Ok(value)) => backspin::words::decimal(value, places) + unit,
            _ => self.value.clone(),
        }
    }
}

/// A match in short: what its heading, its row and a card say. It stands on every clip of it
/// ([`InMatch`]), so another add-on, or a library without this one's own files, still knows it.
#[data]
#[derive(Default)]
#[serde(default)]
pub struct Match {
    /// Unique in its game; [`crate::Matches`] gives it.
    pub id: String,
    /// What the match is known by: the champion played, the map.
    pub who: Thing,
    /// `Ranked Solo`, `Competitive`; may be empty.
    pub mode: String,
    pub started: Time,
    /// When it was last seen running.
    pub ended: Time,
    /// By the game's own clock.
    pub length: Span,
    pub outcome: Outcome,
    pub kda: Kda,
    /// The rounds won and lost, in a game that counts them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<(u32, u32)>,
    /// What the player had at the end.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Thing>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stats: Vec<Stat>,
}

impl Match {
    /// `Victory`, `Victory 13-8`; the rounds alone while nobody said who won.
    pub fn result(&self) -> Option<String> {
        let rounds = self.rounds.map(|(won, lost)| format!("{won}-{lost}"));
        match (self.outcome.word(), rounds) {
            (Some(word), Some(rounds)) => Some(format!("{word} {rounds}")),
            (word, rounds) => word.or(rounds),
        }
    }

    /// `Ahri 12/3/9 · Victory`.
    pub fn in_one_line(&self) -> String {
        let result = self.result().map(|result| format!(" · {result}"));
        format!("{} {}{}", self.who.name, self.kda, result.unwrap_or_default())
    }
}

/// The rest of a match: what only its page shows.
#[data]
#[derive(Default)]
#[serde(default)]
pub struct Detail {
    /// The user's own team first.
    pub teams: Vec<Team>,
    /// The kills the user had a part in, in their order.
    pub kills: Vec<Kill>,
}

#[data]
#[derive(Default)]
#[serde(default)]
pub struct Team {
    /// `Blue team`.
    pub name: String,
    pub players: Vec<Player>,
}

#[data]
#[derive(Default)]
#[serde(default)]
pub struct Player {
    pub name: String,
    pub who: Thing,
    pub kda: Kda,
    /// One more number the game counts: `214 CS`.
    pub line: String,
    pub items: Vec<Thing>,
    pub is_user: bool,
}

/// The user's part in a kill.
#[data]
#[derive(Copy, Default, Eq)]
pub enum Part {
    #[default]
    Kill,
    Death,
    Assist,
}

impl Part {
    /// The kind of a clip's moment it is.
    pub fn moment(self) -> &'static str {
        match self {
            Self::Kill => "kill",
            Self::Death => "death",
            Self::Assist => "assist",
        }
    }
}

/// Who killed whom.
#[data]
#[derive(Default)]
#[serde(default)]
pub struct Kill {
    pub at: Time,
    /// The same on the game's clock.
    pub clock: Span,
    pub part: Part,
    /// `None` for a tower, a minion, a fall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub killer: Option<Thing>,
    pub victim: Thing,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<Thing>,
    /// Which kill of the user's run it is, from 1; zero for what is no kill of theirs.
    pub nth: u8,
    /// What the game calls a run of so many: `Triple kill`; empty for the first.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub run: String,
}

/// How a match stood at a moment of it.
#[data]
#[derive(Default)]
#[serde(default)]
pub struct Standing {
    pub kda: Kda,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rounds: Option<(u32, u32)>,
    /// How long it had been running.
    pub length: Span,
}

impl Standing {
    pub fn of(of: &Match) -> Self {
        Self { kda: of.kda, rounds: of.rounds, length: of.length }
    }

    /// `5/2/3 after 14 min`, `14/9/2 at 8-6`.
    pub fn in_words(&self) -> String {
        match (self.rounds, self.length.millis() / 60_000) {
            (Some((won, lost)), _) => t!("then.rounds", kda = self.kda.to_string(), won, lost),
            (None, 0) => self.kda.to_string(),
            (None, minutes) => t!("then.time", kda = self.kda.to_string(), minutes),
        }
    }
}

/// What a clip knows of its match. Any add-on reads it with
/// `clip.fact_from::<InMatch>("league-of-legends")`.
///
/// Two times stand in it: `cut` is how the match stood when the clip was cut and never changes, a
/// kill at 5/2/3 says 5/2/3 for good; `of` is the match as it is known now, with its result and
/// last numbers once it is over.
#[fact("match")]
#[derive(Default)]
pub struct InMatch {
    pub of: Match,
    /// `None` where nobody saw it: the clip was cut while the add-on was off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<Standing>,
    /// The kills around this clip, also those of a run that began before it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kills: Vec<Kill>,
}

/// A match began. For any add-on that works by matches; the game stands in Backspin's word for it
/// (`league-of-legends`).
#[event("matches/started")]
pub struct MatchStarted {
    pub game: String,
    /// The run of the game it is played in; `None` when Backspin knew of none yet. The user can
    /// close a game and start it again before the end of the first run is told, so what belongs
    /// to a match is kept by this and never by the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunId>,
    pub of: Match,
}

/// A match is over. Its clips carry its result by now, but for one that is still being cut.
#[event("matches/ended")]
pub struct MatchEnded {
    pub game: String,
    /// The run it was played in, as [`MatchStarted::run`] says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunId>,
    pub of: Match,
}
