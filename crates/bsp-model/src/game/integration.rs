//! What each game integration is doing right now, as the recorder sees it: one
//! [`GameIntegration`] per game that has sources, one [`SourceStatus`] per source. The engine
//! builds the list (`bsp-engine` control module `integrations`), the recorder carries it to the app
//! (`bsp-ipc` `Notice::Integrations`), and the settings page shows it. This module is its one home.
//!
//! - **States are what the engine observes** ([`SourceState`]), checked in this order:
//!   - *Off*: the user's switch is off. A push source counts once its API is installed, a poll
//!     source, stats files and screen rules while the game is not in
//!     `AutoClipSettings::disabled_games` (module `source`, The user switches them).
//!   - *A problem*, shown even while the game does not run, because the user acts on it before
//!     the next match: the listener's port is taken ([`SourceState::PortInUse`]), or a reason the
//!     engine reported ([`SourceState::Problem`]): the config file was not installable, the
//!     listener or its token failed, the poll API failed (a certificate that is not the pinned
//!     root's, a broken answer), the game's stats folder was not found or not readable, the
//!     shipped profile did not load, the detector could not open its region pass or stopped
//!     on a GPU error. Each lasts until the engine sees it gone.
//!   - *Not running*: the switch is on and the recorder's session is not this game's.
//!   - *Receiving*: data arrived within our own bound (engine module doc): a push payload, a poll
//!     answer, a detector pass; for stats files, the folder is watched.
//!   - *Mode off*: receiving, and the match that runs is in a mode whose auto clips the user
//!     keeps off (`settings::GameChoices`, CS2's modes). It names the mode by its key
//!     (`ModeDef::key`) and the map, so a new match in an off mode is a new state, and the app
//!     says once per match that auto clips are off.
//!   - *Waiting*: the game runs and the source has no data within that bound yet (a push game
//!     that has not posted, a poll API that does not answer yet, a stats folder not looked at
//!     yet, a detector that has not run yet because capture has not started).
//!
//!   A match report (`GameSource::MatchReport`) uses the same states: off by its own switch or
//!   the game's auto clips, waiting from the game's start and through every match and fetch,
//!   receiving from a report that read until the next match starts, and a problem with the
//!   reason a match's report made no auto clips, until the next match starts.
//!
//!   No other state exists: the engine cannot tell whether the HUD profile fits the picture (a
//!   pass that matches nothing looks the same as a quiet match), and no detector budget stops it.
//! - **No event kinds.** The status lists no kinds: a game declares what it can emit
//!   (`bsp_integration::Game::events`), and both processes link the declarations through
//!   `bsp-games`.
//! - **Last event.** [`SourceStatus::last_event`] is the wall time of the latest event the source
//!   gave the session in this recorder run, whether or not it made a clip; a restart starts with
//!   none.
//! - **One line per game.** [`GameIntegration::headline`] is the source that speaks for the game
//!   (a problem before receiving, before waiting, before not running, before off), so a page
//!   with one status line per game shows what the user needs to know first.

use serde::{Deserialize, Serialize};

use super::{GameId, GameSource};
use crate::time::WallTime;

/// One game with sources and what they do now (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameIntegration {
    pub game: GameId,
    /// The game's "Auto clips" switch (`game::auto_clips_on`).
    pub auto_clips: bool,
    /// One entry per source of the game, in the catalog's order.
    pub sources: Vec<SourceStatus>,
}

impl GameIntegration {
    /// The latest event of any of its sources in this recorder run.
    pub fn last_event(&self) -> Option<WallTime> {
        self.sources.iter().filter_map(|s| s.last_event).max()
    }

    /// The source that speaks for the game (module doc, One line per game); the first of equals.
    pub fn headline(&self) -> Option<&SourceStatus> {
        self.sources.iter().rev().max_by_key(|s| s.state.rank())
    }
}

/// One source of a game and what it does now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStatus {
    pub source: GameSource,
    pub state: SourceState,
    /// The latest event it gave the session in this recorder run (module doc, Last event).
    pub last_event: Option<WallTime>,
}

/// What a source does now (module doc, States).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum SourceState {
    /// The user switched it off.
    Off,
    /// On, and the game does not run.
    NotRunning,
    /// The game runs; no data within the bound yet.
    Waiting,
    /// Data arrived within the bound.
    Receiving,
    /// Data arrives, and the match's mode (its `ModeDef::key`) makes no auto clips (module doc,
    /// Mode off).
    ModeOff { mode: String, map: String },
    /// Another program holds the loopback port the game posts to.
    PortInUse { port: u16 },
    /// The source cannot work, for `reason` (one English sentence from the engine).
    Problem { reason: String },
}

impl SourceState {
    /// Whether the user has something to fix.
    pub const fn is_problem(&self) -> bool {
        matches!(self, Self::PortInUse { .. } | Self::Problem { .. })
    }

    /// How much the state tells the user, for [`GameIntegration::headline`].
    const fn rank(&self) -> u8 {
        match self {
            Self::Off => 0,
            Self::NotRunning => 1,
            Self::Waiting => 2,
            Self::Receiving | Self::ModeOff { .. } => 3,
            Self::PortInUse { .. } | Self::Problem { .. } => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(source: GameSource, state: SourceState) -> SourceStatus {
        SourceStatus { source, state, last_event: None }
    }

    #[test]
    fn the_headline_puts_a_problem_first_and_is_the_first_of_equals() {
        let (push, poll) = (GameSource::LocalApiPush, GameSource::LocalApiPoll);
        let mut game = GameIntegration {
            game: GameId::new("cs2"),
            auto_clips: true,
            sources: vec![
                source(push, SourceState::Receiving),
                source(poll, SourceState::Waiting),
                source(GameSource::ScreenRules, SourceState::Off),
            ],
        };
        assert_eq!(game.headline().map(|s| s.source), Some(push));
        game.sources[2].state = SourceState::Problem { reason: "It broke.".to_owned() };
        assert_eq!(game.headline().map(|s| s.source), Some(GameSource::ScreenRules));
        game.sources[2].state = SourceState::Receiving;
        assert_eq!(game.headline().map(|s| s.source), Some(push), "the first of equals");
        assert!(SourceState::PortInUse { port: 1 }.is_problem());
        assert!(!SourceState::Waiting.is_problem());
    }

    #[test]
    fn the_last_event_is_the_latest_of_its_sources() {
        let push = GameSource::LocalApiPush;
        let mut game = GameIntegration {
            game: GameId::new("dota-2"),
            auto_clips: false,
            sources: vec![
                source(push, SourceState::Off),
                source(GameSource::ScreenRules, SourceState::Off),
            ],
        };
        assert_eq!(game.last_event(), None);
        game.sources[0].last_event = Some(WallTime::from_unix_millis(5));
        game.sources[1].last_event = Some(WallTime::from_unix_millis(9));
        assert_eq!(game.last_event(), Some(WallTime::from_unix_millis(9)));
    }

    #[test]
    fn states_read_and_write_as_tagged_objects() {
        let states = [
            SourceState::NotRunning,
            SourceState::PortInUse { port: 52_317 },
            SourceState::Problem { reason: "No.".to_owned() },
            SourceState::ModeOff { mode: "deathmatch".to_owned(), map: "de_dust2".to_owned() },
        ];
        let json = serde_json::to_string(&states).unwrap();
        assert_eq!(
            json,
            r#"[{"state":"not_running"},{"state":"port_in_use","port":52317},{"state":"problem","reason":"No."},{"state":"mode_off","mode":"deathmatch","map":"de_dust2"}]"#
        );
        assert_eq!(serde_json::from_str::<Vec<SourceState>>(&json).unwrap(), states);
    }

    /// An older recorder still lists event kinds per source (`bsp-ipc`, module `protocol`); the
    /// status reads without them.
    #[test]
    fn a_status_of_an_older_recorder_reads_without_its_event_kinds() {
        let older = r#"{"source":{"kind":"local_api_push"},"state":{"state":"waiting"},"events":["kill","headshot"],"last_event":null}"#;
        let read: SourceStatus = serde_json::from_str(older).unwrap();
        assert_eq!(read, source(GameSource::LocalApiPush, SourceState::Waiting));
    }
}
