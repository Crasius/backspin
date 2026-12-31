//! One poll round of League's Live Client Data API: the active player's name (once per match,
//! kept until a round fails), the event list, then the game time, in that order, so the game
//! time is the newest of the round (module `tracker`, Time). Three GETs on the first round of a
//! match and two after it, over the poll thread's one kept connection (`bsp-events` module
//! `poll`).

use bsp_integration::{LoopbackGet, PollRound, RoundError};
use serde::{Deserialize, Serialize};

use crate::payload::{LeagueEvents, LeagueGameStats, LeagueSnapshot};

const ACTIVE_PLAYER: &str = "/liveclientdata/activeplayername";
const EVENTS: &str = "/liveclientdata/eventdata";
const GAME_STATS: &str = "/liveclientdata/gamestats";

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct LeagueRound {
    player: Option<String>,
}

impl PollRound for LeagueRound {
    type Snapshot = LeagueSnapshot;

    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<LeagueSnapshot, RoundError> {
        let snapshot = self.read_all(api);
        if snapshot.is_err() {
            // A new match may follow, perhaps of another account.
            self.player = None;
        }
        snapshot
    }
}

impl LeagueRound {
    fn read_all(&mut self, api: &mut dyn LoopbackGet) -> Result<LeagueSnapshot, RoundError> {
        let active_player = if let Some(player) = &self.player {
            player.clone()
        } else {
            let player: String = serde_json::from_slice(api.get(ACTIVE_PLAYER)?)?;
            self.player = Some(player.clone());
            player
        };
        let events: LeagueEvents = serde_json::from_slice(api.get(EVENTS)?)?;
        let stats: LeagueGameStats = serde_json::from_slice(api.get(GAME_STATS)?)?;
        let LeagueGameStats { game_time, game_mode } = stats;
        Ok(LeagueSnapshot { active_player, game_time, game_mode, events: events.events })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payload::LeagueEventName;

    /// Riot's documented samples (`docs/games.md`, League of Legends) \[docs\], served by path;
    /// it records every GET and refuses every path once `down` is set.
    #[derive(Default)]
    struct Api {
        asked: Vec<&'static str>,
        down: bool,
    }

    impl LoopbackGet for Api {
        fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
            let (path, body): (&'static str, &'static [u8]) = match path {
                ACTIVE_PLAYER => (ACTIVE_PLAYER, br#""Riot Tuxedo#TXC1""#),
                EVENTS => (
                    EVENTS,
                    br#"{"Events":[{"EventID":0,"EventName":"GameStart","EventTime":0.0325}]}"#,
                ),
                GAME_STATS => (GAME_STATS, br#"{"gameMode":"CLASSIC","gameTime":12.5}"#),
                _ => return Err(RoundError::Failed(format!("unexpected GET {path}"))),
            };
            self.asked.push(path);
            if self.down { Err(RoundError::NotAnswering) } else { Ok(body) }
        }
    }

    #[test]
    fn a_round_reads_the_player_once_per_match_then_the_events_and_the_game_time() {
        let (mut round, mut api) = (LeagueRound::default(), Api::default());
        let first = round.read(&mut api).unwrap();
        let LeagueSnapshot { active_player, game_time, game_mode, events } = &first;
        assert_eq!((active_player.as_str(), *game_time), ("Riot Tuxedo#TXC1", 12.5));
        assert_eq!(game_mode.as_deref(), Some("CLASSIC"), "read with the game time, no GET more");
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].id, events[0].name), (0, LeagueEventName::Other));
        assert_eq!(round.read(&mut api).unwrap(), first, "the player is read once per match");
        assert_eq!(api.asked, [ACTIVE_PLAYER, EVENTS, GAME_STATS, EVENTS, GAME_STATS]);
        api.down = true;
        assert_eq!(round.read(&mut api), Err(RoundError::NotAnswering));
        api = Api::default();
        round.read(&mut api).unwrap();
        assert_eq!(api.asked[0], ACTIVE_PLAYER, "a failed round forgets the player");
    }
}
