//! VALORANT's own text log, `%LOCALAPPDATA%\VALORANT\Saved\Logs\ShooterGame.log`, read line by
//! line (`bsp_integration::log`; a reviewed exception to AC-04, `docs/games.md`, VALORANT). The
//! reader is pure: [`ValorantLog`] takes the lines the tail hands it and states the match, its
//! mode and map, its rounds and its end. The line shapes are those of a real log of client
//! `release-12.04` (counts and masked shapes only).
//!
//! - **Time.** Each line starts with its time in UTC, `[2026.03.14-18.04.31:207][123]` (the
//!   frame number after it is not read); a fact takes the time of its line. A line without that
//!   prefix (the file's header, a message that spans lines) states nothing.
//! - **The match.** `Loopstate changed from MENUS to INGAME` is the player entering a match; the
//!   match is stated once the map-load line (`LogMapLoadModel: Update: [Map Name: Pitt ...]
//!   ... [URL: ...game=/Game/GameModes/...]`) names its mode (module `modes`), with the map's
//!   name; the `MatchId:` line of the load metrics gives its key. `Loopstate changed ... to
//!   MENUS` is the player leaving it. The game's first loop state at its start (`INVALID to
//!   INGAME`, then the menus) loads no mode and so states no match.
//! - **Rounds.** `AShooterGameState::OnRoundEnded for round 'N'` ends round N (from 0) at its
//!   line. The log names no round's start (none in a Deathmatch), so in a mode played
//!   in rounds the first round plays from the map-load line and every next one from
//!   [`ROUND_BREAK`] after the end before it, unless the match ended first. In Deathmatch the one
//!   round line comes after the match's end; whether a bomb mode writes one per round
//!   is not checked.
//! - **The end.** `Match Ended: Completion State: ...` ends the match for the player.
//! - **The report query** ([`RiotMatch`]): when the match ended, or the player left it with its
//!   key known, once per match, if the log also named the player's `pd` host
//!   (`https://pd.<shard>.a.pvp.net`, in the game's own request lines) and its version (`CI
//!   server version: release-...`). Without them there is none.
//! - **Nothing is copied.** The log holds the player's ids and server addresses: the reader
//!   keeps only the values above, checks the match id's form, and nothing writes a line anywhere.

mod modes;
#[cfg(test)]
mod tests;

use std::vec::Drain;

use bsp_integration::{LogFact, LogMatch, LogQuery, LogTracker};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::RoundState;
use bsp_model::time::{TimeSpan, WallTime};
use serde::{Deserialize, Serialize};

pub use self::modes::MODES;
use self::modes::{Mode, map_name};

/// From a round's end to when the next round may first have a kill (module doc, Rounds): our own
/// number, under the round's end screen and the buy phase; not tested.
pub const ROUND_BREAK: TimeSpan = TimeSpan::from_secs(7);

/// What a line has that says something ([`ValorantLog::read`]).
const LOOP_STATE: &str = "Loopstate changed from ";
const MAP_LOAD: &str = "LogMapLoadModel: Update: ";
const MATCH_ID: &str = "[Match Load Times] MatchId: ";
const ROUND_ENDED: &str = "OnRoundEnded for round '";
const MATCH_ENDED: &str = "LogShooterGameState: Match Ended: ";
const VERSION: &str = "CI server version: ";
const PD_HOST: &str = "https://pd.";

/// All of them: the log's other lines never leave the recorder (`LogDef::texts`).
pub const TEXTS: &[&str] =
    &[LOOP_STATE, MAP_LOAD, MATCH_ID, ROUND_ENDED, MATCH_ENDED, VERSION, PD_HOST];

/// What VALORANT's match report needs to find a finished match (module doc, The report query).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RiotMatch {
    /// The match's id: 36 characters of `0-9`, `a-f` and `-`.
    pub id: String,
    /// The player's `pd` host in lowercase (`pd.eu.a.pvp.net`).
    pub pd_host: String,
    /// The client's version as the log names it (`release-12.04-24-4354757`).
    pub client_version: String,
}

/// The match the log follows.
#[derive(Debug, Serialize, Deserialize)]
struct Match {
    entered: WallTime,
    /// Its mode and its facts, once the map-load line named them.
    known: Option<(Mode, String, Vec<Facet>)>,
    key: Option<String>,
    ended: bool,
}

impl Match {
    /// The match as the log states it; `None` before its mode is known.
    fn stated(&self) -> Option<LogMatch> {
        let (mode, value, facets) = self.known.as_ref()?;
        Some(LogMatch {
            started: self.entered,
            key: self.key.clone(),
            mode: mode.def.key.to_owned(),
            mode_value: value.clone(),
            facets: facets.clone(),
        })
    }
}

/// VALORANT's log reader (module doc).
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ValorantLog {
    current: Option<Match>,
    pd_host: Option<String>,
    client_version: Option<String>,
    /// The key of a match that is over and whose query is due.
    due: Option<String>,
    #[serde(skip)]
    out: Vec<LogFact>,
}

impl LogTracker for ValorantLog {
    fn feed(&mut self, line: &str) -> Drain<'_, LogFact> {
        self.out.clear();
        if let Some((at, text)) = timed(line) {
            self.read(at, text);
        }
        self.out.drain(..)
    }

    fn report_query(&mut self) -> Option<LogQuery> {
        let id = self.due.take()?;
        let pd_host = self.pd_host.clone()?;
        let client_version = self.client_version.clone()?;
        Some(LogQuery::new(&RiotMatch { id, pd_host, client_version }))
    }
}

impl ValorantLog {
    /// The facts of the line `text`, written at `at` (module doc).
    fn read(&mut self, at: WallTime, text: &str) {
        if let Some(to) = after(text, LOOP_STATE).and_then(|s| s.split(" to ").nth(1)) {
            self.loop_state(at, to.trim());
        } else if let Some(update) = after(text, MAP_LOAD) {
            self.map_load(at, update);
        } else if let Some(id) = after(text, MATCH_ID) {
            self.match_id(at, id);
        } else if let Some(round) = after(text, ROUND_ENDED) {
            self.round_ended(at, round);
        } else if text.contains(MATCH_ENDED) {
            self.match_ended(at);
        } else if let Some(version) = after(text, VERSION) {
            let version = version.split_whitespace().next().unwrap_or_default();
            self.client_version = (!version.is_empty()).then(|| version.to_owned());
        }
        if let Some(host) = after(text, PD_HOST).and_then(pd_host) {
            self.pd_host = Some(host);
        }
    }

    fn loop_state(&mut self, at: WallTime, to: &str) {
        let left = self.current.take();
        if let Some(left) = left {
            if left.known.is_some() {
                self.out.push(LogFact::Match { at, current: None });
            }
            if !left.ended {
                self.due = left.key.or(self.due.take());
            }
        }
        if to == "INGAME" {
            self.current = Some(Match { entered: at, known: None, key: None, ended: false });
        }
    }

    fn map_load(&mut self, at: WallTime, update: &str) {
        let Some(current) = self.current.as_mut().filter(|current| current.known.is_none()) else {
            return;
        };
        let Some((mode, folder)) = url_option(update, "game=").and_then(Mode::of) else { return };
        let map = between(update, "[Map Name: ", &[" |", "]"]).unwrap_or_default();
        let shown = if mode.def.switch { mode.def.label.source() } else { folder };
        let mut facets = vec![Facet { kind: FacetKind::Mode, value: shown.to_owned() }];
        if !map.is_empty() {
            facets.push(Facet { kind: FacetKind::Map, value: map_name(map).to_owned() });
        }
        current.known = Some((mode, folder.to_owned(), facets));
        self.out.push(LogFact::Match { at, current: current.stated() });
        if mode.rounds {
            self.out.push(LogFact::Round { at, state: RoundState::Playing, round: Some(0) });
        }
    }

    fn match_id(&mut self, at: WallTime, rest: &str) {
        let Some(current) = self.current.as_mut().filter(|current| current.key.is_none()) else {
            return;
        };
        let id = rest.split([',', ' ']).next().unwrap_or_default().to_ascii_lowercase();
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c) || c == '-';
        if id.len() != 36 || !id.chars().all(hex) {
            return;
        }
        current.key = Some(id);
        if let Some(stated) = current.stated() {
            self.out.push(LogFact::Match { at, current: Some(stated) });
        }
    }

    fn round_ended(&mut self, at: WallTime, rest: &str) {
        let Some(current) = self.current.as_ref().filter(|current| current.known.is_some()) else {
            return;
        };
        let Some(round) = rest.split('\'').next().and_then(|n| n.parse::<u32>().ok()) else {
            return;
        };
        self.out.push(LogFact::Round { at, state: RoundState::Over, round: Some(round) });
        let rounds = current.known.as_ref().is_some_and(|(mode, ..)| mode.rounds);
        if rounds && !current.ended {
            let next = WallTime::from_unix_millis(at.as_unix_millis() + ROUND_BREAK.as_millis());
            let round = Some(round.saturating_add(1));
            self.out.push(LogFact::Round { at: next, state: RoundState::Playing, round });
        }
    }

    fn match_ended(&mut self, at: WallTime) {
        let Some(current) = self.current.as_mut().filter(|current| !current.ended) else {
            return;
        };
        if current.known.is_none() {
            return;
        }
        current.ended = true;
        self.due = current.key.clone().or(self.due.take());
        self.out.push(LogFact::MatchEnded { at });
    }
}

/// The text after the first `marker` in `text`.
fn after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.find(marker).and_then(|at| text.get(at + marker.len()..))
}

/// The text after `start` up to the first of `ends`.
fn between<'a>(text: &'a str, start: &str, ends: &[&str]) -> Option<&'a str> {
    let rest = after(text, start)?;
    let end = ends.iter().filter_map(|end| rest.find(end)).min().unwrap_or(rest.len());
    rest.get(..end)
}

/// The value of the URL option `name` (`game=`): up to the next `?`, `#`, `]` or space.
fn url_option<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let rest = after(text, name)?;
    let end = rest.find(['?', '#', ']', ' ']).unwrap_or(rest.len());
    rest.get(..end)
}

/// The `pd` host whose name follows `https://pd.` in `rest`, when it is one of Riot's
/// (`pd.<shard>.a.pvp.net`).
fn pd_host(rest: &str) -> Option<String> {
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-'));
    let host = format!("pd.{}", rest.get(..end.unwrap_or(rest.len()))?).to_ascii_lowercase();
    let shard = host.strip_prefix("pd.")?.strip_suffix(".a.pvp.net")?;
    let named = !shard.is_empty() && shard.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    named.then_some(host)
}

/// A line's time and the text after its prefix (module doc, Time).
fn timed(line: &str) -> Option<(WallTime, &str)> {
    let stamp = line.strip_prefix('[')?.get(..23)?;
    let text = line.get(24..)?;
    let bytes = stamp.as_bytes();
    let separators = [(4, b'.'), (7, b'.'), (10, b'-'), (13, b'.'), (16, b'.'), (19, b':')];
    if separators.iter().any(|(at, byte)| bytes.get(*at) != Some(byte)) {
        return None;
    }
    let number = |from: usize, to: usize| stamp.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second, millis) =
        (number(11, 13)?, number(14, 16)?, number(17, 19)?, number(20, 23)?);
    let valid = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 61;
    if !valid {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some((WallTime::from_unix_millis(seconds * 1000 + millis), text))
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
