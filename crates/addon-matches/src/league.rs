//! One round of League of Legends' Live Client Data API for the match's facts: who plays, the
//! list of players with their champion and score, the game's time and mode, and how it ended.

use bsp_integration::{LoopbackGet, PollRound, RoundError};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// The match as one round shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub champion: String,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub mode: String,
    /// Seconds since the match began.
    pub game_time: f64,
    /// `None` until the game says how it ended.
    pub won: Option<bool>,
}

#[derive(Default)]
pub struct MatchRound;

impl PollRound for MatchRound {
    type Snapshot = Seen;

    fn read(&mut self, api: &mut dyn LoopbackGet) -> Result<Seen, RoundError> {
        let me: String = get(api, "/liveclientdata/activeplayername")?;
        if me.is_empty() {
            return Err(RoundError::NotAnswering);
        }
        let players: Vec<Player> = get(api, "/liveclientdata/playerlist")?;
        let player = players.into_iter().find(|p| p.is(&me)).ok_or(RoundError::NotAnswering)?;
        let stats: Stats = get(api, "/liveclientdata/gamestats")?;
        let events: Events = get(api, "/liveclientdata/eventdata")?;
        let end = events.events.into_iter().find(|event| event.name == "GameEnd");
        Ok(Seen {
            champion: player.champion_name,
            kills: player.scores.kills,
            deaths: player.scores.deaths,
            assists: player.scores.assists,
            mode: stats.game_mode,
            game_time: stats.game_time,
            won: end.and_then(|end| end.result).map(|result| result == "Win"),
        })
    }
}

fn get<T: DeserializeOwned>(api: &mut dyn LoopbackGet, path: &str) -> Result<T, RoundError> {
    serde_json::from_slice(api.get(path)?).map_err(|e| RoundError::Failed(format!("{path}: {e}")))
}

impl Player {
    /// Whether `me` names this player, with the Riot tag or without it.
    fn is(&self, me: &str) -> bool {
        [&self.riot_id, &self.summoner_name]
            .into_iter()
            .any(|name| name == me || name.split_once('#').is_some_and(|(name, _)| name == me))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    champion_name: String,
    #[serde(default)]
    riot_id: String,
    #[serde(default)]
    summoner_name: String,
    scores: Scores,
}

#[derive(Deserialize)]
struct Scores {
    kills: u32,
    deaths: u32,
    assists: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    #[serde(default)]
    game_mode: String,
    game_time: f64,
}

#[derive(Deserialize)]
struct Events {
    #[serde(rename = "Events", default)]
    events: Vec<Ended>,
}

#[derive(Deserialize)]
struct Ended {
    #[serde(rename = "EventName")]
    name: String,
    #[serde(rename = "Result", default)]
    result: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Api {
        player: &'static str,
        events: &'static str,
    }

    impl LoopbackGet for Api {
        fn get(&mut self, path: &str) -> Result<&[u8], RoundError> {
            Ok(match path {
                "/liveclientdata/activeplayername" => self.player,
                "/liveclientdata/playerlist" => {
                    r#"[{"championName":"Lucian","riotId":"Skarif#LAN","summonerName":"Skarif#LAN",
                        "team":"CHAOS","scores":{"kills":9,"deaths":2,"assists":4,"creepScore":0}},
                       {"championName":"Kha'Zix","riotId":"Mid Player#ONE","summonerName":"Mid Player#ONE",
                        "team":"ORDER","scores":{"kills":8,"deaths":3,"assists":12,"creepScore":40}}]"#
                }
                "/liveclientdata/gamestats" => r#"{"gameMode":"KIWI","gameTime":612.5}"#,
                "/liveclientdata/eventdata" => self.events,
                _ => return Err(RoundError::Failed(path.to_owned())),
            }
            .as_bytes())
        }
    }

    const PLAYING: &str = r#"{"Events":[{"EventID":0,"EventName":"GameStart","EventTime":0.03}]}"#;

    fn read(player: &'static str, events: &'static str) -> Result<Seen, RoundError> {
        MatchRound.read(&mut Api { player, events })
    }

    #[test]
    fn the_player_on_this_pc_is_found_with_champion_and_score() {
        let seen = read(r#""Mid Player#ONE""#, PLAYING).unwrap();
        assert_eq!(seen.champion, "Kha'Zix");
        assert_eq!((seen.kills, seen.deaths, seen.assists), (8, 3, 12));
        assert_eq!((seen.mode.as_str(), seen.game_time, seen.won), ("KIWI", 612.5, None));
    }

    #[test]
    fn a_name_without_its_tag_is_found_too() {
        assert_eq!(read(r#""Mid Player""#, PLAYING).unwrap().champion, "Kha'Zix");
    }

    #[test]
    fn a_player_who_is_not_in_the_list_is_no_match() {
        assert_eq!(read(r#""""#, PLAYING), Err(RoundError::NotAnswering));
        assert_eq!(read(r#""Somebody#X""#, PLAYING), Err(RoundError::NotAnswering));
    }

    #[test]
    fn the_end_says_who_won() {
        let won = r#"{"Events":[{"EventName":"GameEnd","Result":"Win"}]}"#;
        let lost = r#"{"Events":[{"EventName":"GameEnd","Result":"Lose"}]}"#;
        assert_eq!(read(r#""Mid Player#ONE""#, won).unwrap().won, Some(true));
        assert_eq!(read(r#""Mid Player#ONE""#, lost).unwrap().won, Some(false));
    }
}
