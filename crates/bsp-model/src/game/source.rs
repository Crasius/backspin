//! Event sources: the ways a game's moments reach the recorder for auto clips. A game has zero or
//! more, at most one of each kind; catalog games and detected games carry them the same way, in
//! [`GameProfile::sources`](super::GameProfile::sources). Every source ships with the app (fixed
//! integrations): each game's integration crate fills the list (`bsp-games`), and detected games
//! keep none. Manual clips, bookmarks and long recordings work for every game through the hotkeys
//! and are no source.
//!
//! - **Kinds are transports.** [`GameSource::LocalApiPush`]: the game posts its state to the
//!   recorder's loopback listener through Valve's Game State Integration, once the user
//!   installed the integration's config file (rule `anticheat`, AC-04).
//!   [`GameSource::LocalApiPoll`]: the recorder asks the game's official loopback API itself
//!   while the game runs (League of Legends' Live Client Data API on `127.0.0.1:2999`).
//!   [`GameSource::StatsFiles`]: the recorder reads the stats file the game writes into its own
//!   folder after each finished run, and a run that beats its series' best is a highscore
//!   (KovaaK's, Aim Lab). [`GameSource::LogFile`]: the recorder reads the text
//!   log the game writes for itself while its session runs, for the match, its mode and map and
//!   its rounds (VALORANT's `ShooterGame.log`, the user's exception to AC-04).
//!   [`GameSource::MatchReport`]: the recorder asks the game's publisher for the user's moments
//!   of a match once it ended, and cuts that match's auto clips then from the replay buffer
//!   (the user's switch `IntegrationSettings::report_on` beside the game's auto clips).
//!   [`GameSource::ScreenRules`]: the HUD rules of the
//!   game's shipped profile, in the HUD language the user plays in, run on the captured frames
//!   (rule `detect`). Shipped sound cues join later as a kind of their own.
//! - **Games are plug-ins.** The kinds are a closed set: each is machinery of its own in the
//!   engine (a listener, a poll thread, a folder watch, the detector). The games are an open set:
//!   a game's integration crate (`crates/game-<id>`) describes its source for that machinery (its
//!   folders, its address, its file format, its HUD profiles) and brings its payload types and
//!   tracker or reader (`bsp-integration`).
//!   So a source is named by its game and its kind, and no code outside the game's crate keys on
//!   a game's id.
//! - **The user switches them, one switch per game.** A push source counts once its game is in
//!   `IntegrationSettings::installed`; poll sources, stats files, log files and screen rules run
//!   while the game is not in `AutoClipSettings::disabled_games`, the trigger policy's per-game
//!   switch for every source.
//!   The game's one "Auto clips" switch sets both (module `auto_clips`).

use serde::{Deserialize, Serialize};

/// One event source of a game (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum GameSource {
    /// The game posts to the recorder's loopback listener through Valve's Game State Integration.
    LocalApiPush,
    /// The recorder reads the game's loopback API while the game's session runs.
    LocalApiPoll,
    /// The recorder reads the stats file of each run the game finishes while its session runs.
    StatsFiles,
    /// The recorder reads the game's own text log while the game's session runs.
    LogFile,
    /// The recorder asks the game's publisher for the moments of each match after it ended.
    MatchReport,
    /// The HUD rules of the game's shipped profile.
    ScreenRules,
}

impl GameSource {
    /// "Counter-Strike 2 integration" for a push or poll source and stats files, "THE FINALS
    /// detection" for screen rules, "VALORANT match data" for a match report: the settings row,
    /// the log and the failure reports.
    pub fn label(self, game: &str) -> String {
        match self {
            Self::LocalApiPush | Self::LocalApiPoll | Self::StatsFiles | Self::LogFile => {
                format!("{game} integration")
            }
            Self::MatchReport => format!("{game} match data"),
            Self::ScreenRules => format!("{game} detection"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_read_and_write_as_tagged_objects() {
        let sources = [
            GameSource::LocalApiPush,
            GameSource::LocalApiPoll,
            GameSource::StatsFiles,
            GameSource::LogFile,
            GameSource::MatchReport,
            GameSource::ScreenRules,
        ];
        let json = serde_json::to_string(&sources).unwrap();
        assert_eq!(
            json,
            r#"[{"kind":"local_api_push"},{"kind":"local_api_poll"},{"kind":"stats_files"},{"kind":"log_file"},{"kind":"match_report"},{"kind":"screen_rules"}]"#
        );
        assert_eq!(serde_json::from_str::<Vec<GameSource>>(&json).unwrap(), sources);
        assert_eq!(GameSource::LocalApiPush.label("Dota 2"), "Dota 2 integration");
        assert_eq!(GameSource::StatsFiles.label("KovaaK's"), "KovaaK's integration");
        assert_eq!(GameSource::LogFile.label("VALORANT"), "VALORANT integration");
        assert_eq!(GameSource::MatchReport.label("VALORANT"), "VALORANT match data");
    }
}
