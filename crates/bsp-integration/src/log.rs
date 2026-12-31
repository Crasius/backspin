//! A game's text log (`GameSource::LogFile`): the file a game writes for itself while it runs,
//! which the recorder reads while the game's session runs, for the facts of the match the
//! player is in. Read shared and never written; no process or memory of the game is touched
//! (rule `anticheat`, AC-02; reading a log is no documented channel, so each game that has this
//! source is a reviewed exception to AC-04, recorded in `docs/games.md`).
//!
//! - **The file** is a constant of the game: a root the machinery finds ([`LogRoot`]), the
//!   folder below it ([`LogDef::folder`]) and the file's name ([`LogDef::file`]). The game makes a
//!   new file at each start; the machinery follows it (`bsp_events::log_tail`).
//! - **A tracker** ([`LogTracker`]) is the game's pure line reader: it takes each whole line in
//!   the file's order and states what the line changed ([`LogFact`]): the player's match (its
//!   start, its key, its mode and its facets), a round's state with the game's round number, and
//!   the match's end. Each fact carries the time the line itself names, on the wall clock; the
//!   engine maps it to its own clock, so a line the game flushed late still lands where it
//!   happened. A tracker reads the line's time itself: the line's format is the game's.
//! - **Facts, not events.** A log source states the match, the mode gate and the rounds of the
//!   run; the moments themselves come from the game's other sources. A match is stated only once
//!   its mode is known, so the mode gate never opens on a match whose mode is not read yet.
//! - **A round state for later** ([`LogFact::Round`]): a game whose log names only the end of a
//!   round may state the next round's start at a time after the line, the end plus the break the
//!   game always keeps; the engine applies it when its time has come and drops it when the match
//!   ends first.
//! - **The report query** ([`LogTracker::report_query`]): once per match, when the log shows the
//!   match is over for the player, a tracker may hand over what the match report needs to find
//!   the match (`GameSource::MatchReport`). A [`LogQuery`] is the game's own type as text, which
//!   goes out with the log's facts and comes back with the report's fetch; nobody else reads it.
//! - **No line leaves the tracker.** A log line may hold the player's ids and server addresses:
//!   facts carry only what the tracker took from a line, and nothing logs a line.

use std::fmt;
use std::vec::Drain;

use bsp_model::clip::Facet;
use bsp_model::event::RoundState;
use bsp_model::kept::{self, Str};
use bsp_model::time::WallTime;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Memory;

/// A game's text log (module doc).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct LogDef {
    /// Where the game keeps its log folder.
    pub root: LogRoot,
    /// The log folder below the root, one folder name per entry.
    #[serde(deserialize_with = "kept::texts")]
    pub folder: &'static [Str],
    /// The file the game writes now; older ones it renames.
    #[serde(deserialize_with = "kept::text")]
    pub file: Str,
    /// What the tracker looks for in a line: one without any of these is not handed to it. None:
    /// every line is. A game writes a hundred lines for one that says something, and each would
    /// wake the game's code. All of them have to stand here: a line that is missing here is missed.
    #[serde(default, deserialize_with = "kept::texts", skip_serializing_if = "<[Str]>::is_empty")]
    pub texts: &'static [Str],
}

impl LogDef {
    /// Whether the tracker has to see `line`.
    pub fn reads(&self, line: &str) -> bool {
        self.texts.is_empty() || self.texts.iter().any(|text| line.contains(text))
    }

    /// Every fact `lines` state to `log`, in their order, for the tests of a tracker; or the first
    /// line it takes something from although [`Self::texts`] leaves it out. The recorder never hands
    /// it such a line, and nothing else says so.
    pub fn facts<'a, T: LogTracker>(
        &self,
        log: &mut T,
        lines: impl IntoIterator<Item = &'a str>,
    ) -> Result<Vec<LogFact>, &'a str> {
        let mut all = Vec::new();
        for line in lines {
            let before = Memory::keep(log);
            let facts = all.len();
            all.extend(log.feed(line));
            if !self.reads(line) && (all.len() > facts || Memory::keep(log) != before) {
                return Err(line);
            }
        }
        Ok(all)
    }
}

/// The folder a game's log folder lies below (module doc, The file).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogRoot {
    /// The user's `AppData\Local`.
    LocalAppData,
}

/// The player's match as a log states it (module doc, Facts, not events).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogMatch {
    /// When the player entered it, by the line that said so.
    pub started: WallTime,
    /// The match's own name in the game, once a line named it.
    pub key: Option<String>,
    /// The key of its mode, one of the game's `Game::modes`.
    pub mode: String,
    /// The raw value the game named the mode by, for the recorder's log.
    pub mode_value: String,
    /// The facts the library files its clips under (`bsp_model::clip::facets`).
    pub facets: Vec<Facet>,
}

/// What one line of a log changed (module doc, A tracker).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogFact {
    /// The player's match at `at`: entered, or more of it known; `None` once the player is back
    /// in the menus.
    Match { at: WallTime, current: Option<LogMatch> },
    /// A round's state at `at`, with the game's number of the round when the line names it
    /// (module doc, A round state for later).
    Round { at: WallTime, state: RoundState, round: Option<u32> },
    /// The match is over for the player.
    MatchEnded { at: WallTime },
}

/// What a game crate implements for its log (module doc, A tracker).
pub trait LogTracker: Default + fmt::Debug + Serialize + DeserializeOwned + Send + 'static {
    /// The facts the whole line `line` (without its line end) adds to what it has read.
    fn feed(&mut self, line: &str) -> Drain<'_, LogFact>;

    /// What the match report needs of the match that just ended, once per match (module doc,
    /// The report query).
    fn report_query(&mut self) -> Option<LogQuery> {
        None
    }
}

/// A game's own description of a finished match for its report (module doc, The report query).
/// It holds no credential: those exist for one attempt of the fetch.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogQuery(String);

impl LogQuery {
    /// `query` as text; one that does not write is read back as no query at all.
    pub fn new<T: Serialize>(query: &T) -> Self {
        Self(serde_json::to_string(query).unwrap_or_default())
    }

    /// The typed query, when it is a `T`.
    pub fn get<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_str(&self.0).ok()
    }
}

impl fmt::Debug for LogQuery {
    /// Names no content: a query may hold the match's id.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogQuery").finish_non_exhaustive()
    }
}

/// A game's tracker, its type put away.
pub trait DynLogTracker: fmt::Debug + Send {
    fn feed(&mut self, line: &str, out: &mut dyn FnMut(LogFact));
    fn report_query(&mut self) -> Option<LogQuery>;
    fn memory(&self) -> Memory;
}

impl<T: LogTracker> DynLogTracker for T {
    fn feed(&mut self, line: &str, out: &mut dyn FnMut(LogFact)) {
        LogTracker::feed(self, line).for_each(out);
    }

    fn report_query(&mut self) -> Option<LogQuery> {
        LogTracker::report_query(self)
    }

    fn memory(&self) -> Memory {
        Memory::keep(self)
    }
}

/// A tracker type, erased.
#[derive(Clone, Copy, Debug)]
pub struct LogTrackerDef {
    recall: fn(&Memory) -> Box<dyn DynLogTracker>,
}

impl LogTrackerDef {
    pub const fn of<T: LogTracker>() -> Self {
        Self { recall: recall::<T> }
    }

    /// A new tracker that has read nothing: for a new tail and a new file.
    pub fn tracker(self) -> Box<dyn DynLogTracker> {
        self.recall(&Memory::default())
    }

    /// The tracker that kept `memory`.
    pub fn recall(self, memory: &Memory) -> Box<dyn DynLogTracker> {
        (self.recall)(memory)
    }
}

fn recall<T: LogTracker>(memory: &Memory) -> Box<dyn DynLogTracker> {
    Box::new(memory.recall::<T>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says of each `end` that a match ended, and remembers how often it saw `begin`.
    #[derive(Debug, Default, Serialize, Deserialize)]
    struct Ends(Vec<LogFact>, u32);

    impl LogTracker for Ends {
        fn feed(&mut self, line: &str) -> Drain<'_, LogFact> {
            self.1 += u32::from(line.contains("begin"));
            if line.contains("end") {
                self.0.push(LogFact::MatchEnded { at: WallTime::default() });
            }
            self.0.drain(..)
        }
    }

    /// A tracker that learned to read a new line is of no use before the line is in the texts.
    #[test]
    fn a_line_the_tracker_reads_and_the_texts_leave_out_is_named() {
        let def = |texts| LogDef { root: LogRoot::LocalAppData, folder: &[], file: "a.log", texts };
        let facts = |def: LogDef, lines: [&'static str; 3]| {
            def.facts(&mut Ends::default(), lines).map(|facts| facts.len())
        };
        let lines = ["a word", "begin", "end"];
        assert_eq!(facts(def(&["begin", "end"]), lines), Ok(1));
        assert_eq!(facts(def(&[]), lines), Ok(1), "every line is handed to it");
        assert_eq!(facts(def(&["begin"]), lines), Err("end"), "a fact nobody would hear");
        assert_eq!(facts(def(&["end"]), lines), Err("begin"), "or one that comes out wrong later");
    }

    #[test]
    fn a_log_query_gives_only_its_type_and_prints_no_content() {
        let query = LogQuery::new(&7_u32);
        assert_eq!(query.get::<u32>(), Some(7));
        assert_eq!(query.get::<String>(), None, "another type");
        assert_eq!(format!("{query:?}"), "LogQuery { .. }", "no content");
    }
}
