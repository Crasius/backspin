//! The League of Legends payloads: the JSON of the Live Client Data API's endpoints the round reads
//! (module `round`). Field names and values come from Riot's developer docs and the sample files
//! they link, `docs/games.md` (League of Legends) cites each; no real response was checked against
//! them \[docs\].
//!
//! - **Only what the tracker reads is typed:** `EventID`, `EventName`, `EventTime`, `KillerName`,
//!   `VictimName`, `Assisters` and `Result` of each event, `gameTime` and `gameMode` of the game
//!   stats, and the active player's name. Every other field is ignored, so a field whose type
//!   we would guess wrong cannot make a response malformed; every typed field but the event's
//!   id, name and time is optional.
//! - **Event names** the tracker uses are typed ([`LeagueEventName`]); every other name (turrets,
//!   dragons, `Multikill`, `Ace`, a name of a newer game version) reads as `Other`.
//! - **Names of players** in events are Riot ID game names (`"Riot Tuxedo"`), while the active
//!   player's name is the whole Riot ID (`"Riot Tuxedo#TXC1"`) \[docs\]; the tracker compares both
//!   forms (module `tracker`, Who).

use serde::Deserialize;

/// `GET /liveclientdata/eventdata`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct LeagueEvents {
    #[serde(rename = "Events", default)]
    pub events: Vec<LeagueEvent>,
}

/// One entry of `Events`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LeagueEvent {
    #[serde(rename = "EventID")]
    pub id: i64,
    #[serde(rename = "EventName")]
    pub name: LeagueEventName,
    /// Game time in seconds.
    #[serde(rename = "EventTime")]
    pub time: f64,
    #[serde(rename = "KillerName", default)]
    pub killer: Option<String>,
    #[serde(rename = "VictimName", default)]
    pub victim: Option<String>,
    #[serde(rename = "Assisters", default)]
    pub assisters: Vec<String>,
    /// `Win` or `Lose` on `GameEnd`.
    #[serde(rename = "Result", default)]
    pub result: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum LeagueEventName {
    ChampionKill,
    GameEnd,
    #[serde(other)]
    Other,
}

/// `GET /liveclientdata/gamestats`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LeagueGameStats {
    /// The match clock in seconds, the clock of `EventTime`.
    #[serde(rename = "gameTime")]
    pub game_time: f64,
    /// The match's game mode as the API names it (`CLASSIC`, `ARAM`); Riot's docs list the field
    /// without its values \[docs\].
    #[serde(rename = "gameMode", default)]
    pub game_mode: Option<String>,
}

/// One round of the poll: the active player, the match clock and every event so far.
#[derive(Clone, Debug, PartialEq)]
pub struct LeagueSnapshot {
    /// `GET /liveclientdata/activeplayername`: the Riot ID of the player on this PC.
    pub active_player: String,
    pub game_time: f64,
    /// `gameMode` of the game stats, when they hold one.
    pub game_mode: Option<String>,
    pub events: Vec<LeagueEvent>,
}
