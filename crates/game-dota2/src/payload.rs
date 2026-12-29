//! The Dota 2 payload: the JSON body Dota 2 posts through its Game State Integration. Valve
//! publishes no schema for Dota 2's; the field names and values here come from the open-source
//! clients `docs/games.md` (Dota 2, Events) cites: antonpup/Dota2GSI (`Nodes/Map.cs`,
//! `Nodes/Provider.cs`, `Nodes/PlayerProvider/PlayerDetails.cs`) and the payloads in the tests of
//! tomasfarias/dota-gsi; no real payload was checked against them yet \[docs\].
//!
//! - **Only what the tracker reads is typed:** `provider.appid` (the envelope), `map.matchid`,
//!   `map.win_team`, `player.steamid`, `player.team_name`, `player.kills`, `player.deaths` and
//!   `player.assists`. Every other field is ignored, so a field whose type we would guess wrong
//!   cannot make a payload malformed. Every typed field is optional.
//! - **`matchid`** is a string in the payload of dota-gsi's tests (`"0"`, from a hero demo) and a
//!   64-bit number in the type of `Dota2GSI`; both read.
//! - **The local player only.** While the player plays, `player` holds their own numbers. While
//!   they spectate, `player` holds `team2`, `team3`, ... with every player (the `Player` node of
//!   `Dota2GSI`); none of the typed fields is then at the top, so such a payload reports nothing.

use serde::{Deserialize, Serialize};

/// One POST body of Dota 2.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Dota2Payload {
    pub map: Option<Dota2Map>,
    pub player: Option<Dota2Player>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Dota2Map {
    pub matchid: Option<MatchId>,
    /// `none` until the match is decided, then the winning side.
    pub win_team: Option<Side>,
}

/// A match id as either type the sources show (module doc).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MatchId {
    Text(String),
    Number(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Radiant,
    Dire,
    /// `none`, spectators or a value of a newer game version.
    #[serde(other)]
    Other,
}

/// The local player's numbers in this match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Dota2Player {
    pub steamid: Option<String>,
    pub team_name: Option<Side>,
    pub kills: Option<i64>,
    pub deaths: Option<i64>,
    pub assists: Option<i64>,
}
