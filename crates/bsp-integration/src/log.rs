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
//!   the match (`GameSource::MatchReport`), erased as [`LogQuery`] since its
//!   type is the game's. Nothing reads it in this crate.
//! - **No line leaves the tracker.** A log line may hold the player's ids and server addresses:
//!   facts carry only what the tracker took from a line, and nothing logs a line.

use std::any::Any;
use std::fmt;
use std::vec::Drain;

use bsp_model::clip::Facet;
use bsp_model::event::RoundState;
use bsp_model::game::ModeDef;
use bsp_model::time::WallTime;

/// A game's text log (module doc).
#[derive(Debug)]
pub struct LogDef {
    /// Where the game keeps its log folder.
    pub root: LogRoot,
    /// The log folder below the root, one folder name per entry.
    pub folder: &'static [&'static str],
    /// The file the game writes now; older ones it renames.
    pub file: &'static str,
    pub tracker: LogTrackerDef,
}

/// The folder a game's log folder lies below (module doc, The file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogRoot {
    /// The user's `AppData\Local`.
    LocalAppData,
}

/// The player's match as a log states it (module doc, Facts, not events).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogMatch {
    /// When the player entered it, by the line that said so.
    pub started: WallTime,
    /// The match's own name in the game, once a line named it.
    pub key: Option<String>,
    /// Its mode, one of the game's `Game::modes`.
    pub mode: &'static ModeDef,
    /// The raw value the game named the mode by, for the recorder's log.
    pub mode_value: String,
    /// The facts the library files its clips under (`bsp_model::clip::facets`).
    pub facets: Vec<Facet>,
}

/// What one line of a log changed (module doc, A tracker).
#[derive(Clone, Debug, PartialEq, Eq)]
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
pub trait LogTracker: Default + fmt::Debug + Send + 'static {
    /// The facts the whole line `line` (without its line end) adds to what it has read.
    fn feed(&mut self, line: &str) -> Drain<'_, LogFact>;

    /// What the match report needs of the match that just ended, once per match (module doc,
    /// The report query).
    fn report_query(&mut self) -> Option<LogQuery> {
        None
    }
}

/// A game's own description of a finished match for its report, erased (module doc, The report
/// query).
pub struct LogQuery(Box<dyn Any + Send>);

impl LogQuery {
    pub fn new<T: Send + 'static>(query: T) -> Self {
        Self(Box::new(query))
    }

    /// The typed query, when it is a `T`.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
}

impl fmt::Debug for LogQuery {
    /// Names no content: a query may hold the match's id.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogQuery").finish_non_exhaustive()
    }
}

/// A game's tracker as the tail thread holds it.
pub trait DynLogTracker: fmt::Debug + Send {
    fn feed(&mut self, line: &str, out: &mut dyn FnMut(LogFact));
    fn report_query(&mut self) -> Option<LogQuery>;
}

impl<T: LogTracker> DynLogTracker for T {
    fn feed(&mut self, line: &str, out: &mut dyn FnMut(LogFact)) {
        LogTracker::feed(self, line).for_each(out);
    }

    fn report_query(&mut self) -> Option<LogQuery> {
        LogTracker::report_query(self)
    }
}

/// A tracker type, erased.
#[derive(Debug)]
pub struct LogTrackerDef {
    make: fn() -> Box<dyn DynLogTracker>,
}

impl LogTrackerDef {
    pub const fn of<T: LogTracker>() -> Self {
        Self { make: make::<T> }
    }

    /// A new tracker that has read nothing: for a new tail and a new file.
    pub fn tracker(&self) -> Box<dyn DynLogTracker> {
        (self.make)()
    }
}

fn make<T: LogTracker>() -> Box<dyn DynLogTracker> {
    Box::<T>::default()
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::FacetKind;

    use super::*;

    static MODE: ModeDef = ModeDef {
        key: "ranked",
        label: "Ranked",
        in_a_match: "Ranked",
        on_by_default: true,
        switch: true,
    };

    /// `<millis> start`, `<millis> round <n>`, `<millis> end`: a match on the map `dust`.
    #[derive(Debug, Default)]
    struct Lines {
        out: Vec<LogFact>,
        ended: bool,
    }

    impl LogTracker for Lines {
        fn feed(&mut self, line: &str) -> Drain<'_, LogFact> {
            let mut words = line.split(' ');
            let at = words.next().and_then(|millis| millis.parse().ok());
            let at = WallTime::from_unix_millis(at.unwrap_or_default());
            let fact = match (words.next(), words.next().and_then(|n| n.parse().ok())) {
                (Some("start"), _) => Some(LogFact::Match {
                    at,
                    current: Some(LogMatch {
                        started: at,
                        key: None,
                        mode: &MODE,
                        mode_value: "ranked".to_owned(),
                        facets: vec![Facet { kind: FacetKind::Map, value: "dust".to_owned() }],
                    }),
                }),
                (Some("round"), round) => {
                    Some(LogFact::Round { at, state: RoundState::Over, round })
                }
                (Some("end"), _) => {
                    self.ended = true;
                    Some(LogFact::MatchEnded { at })
                }
                _ => None,
            };
            self.out.extend(fact);
            self.out.drain(..)
        }

        fn report_query(&mut self) -> Option<LogQuery> {
            std::mem::take(&mut self.ended).then(|| LogQuery::new(7_u32))
        }
    }

    #[test]
    fn an_erased_tracker_states_its_facts_and_hands_its_query_over_once() {
        const DEF: LogTrackerDef = LogTrackerDef::of::<Lines>();
        let mut tracker = DEF.tracker();
        let mut facts = Vec::new();
        for line in ["10 start", "noise", "20 round 3", "30 end"] {
            tracker.feed(line, &mut |fact| facts.push(fact));
        }
        assert_eq!(facts.len(), 3, "{facts:?}");
        let round = LogFact::Round {
            at: WallTime::from_unix_millis(20),
            state: RoundState::Over,
            round: Some(3),
        };
        assert_eq!(facts[1], round);
        let query = tracker.report_query().expect("the match ended");
        assert_eq!(query.get::<u32>(), Some(&7));
        assert_eq!(query.get::<String>(), None, "another type");
        assert_eq!(format!("{query:?}"), "LogQuery { .. }", "no content");
        assert!(tracker.report_query().is_none(), "once");
        assert!(DEF.tracker().report_query().is_none(), "a new tracker read nothing");
    }
}
