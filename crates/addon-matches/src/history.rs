//! The finished matches as the League client on this PC lists them: the final score, who won and
//! the place in Arena, which the match's own API does not tell. The client's local API is not
//! supported by Riot for other programs, so a field that is missing only leaves a match out.

use std::collections::HashMap;

use serde::Deserialize;

use crate::matches::{ARENA, Match};

/// How long after a match's creation its end may come on top of the game's own time, in
/// milliseconds: the loading screen (our own bound).
pub const LOADING: i64 = 5 * 60_000;

/// The champions' names by id, from the client's own list.
pub fn names(body: &[u8]) -> serde_json::Result<HashMap<i64, String>> {
    let list: Vec<Champion> = serde_json::from_slice(body)?;
    Ok(list.into_iter().map(|champion| (champion.id, champion.name)).collect())
}

/// The matches of the player's history in `body`, the oldest first. The client lists only the
/// player in each; a match that lists more is left out rather than shown with another's score.
pub fn matches(body: &[u8], names: &HashMap<i64, String>) -> serde_json::Result<Vec<Match>> {
    let history: History = serde_json::from_slice(body)?;
    let mut list: Vec<Match> =
        history.games.games.into_iter().filter_map(|game| read(game, names)).collect();
    list.sort_by_key(|found| found.started);
    Ok(list)
}

fn read(game: serde_json::Value, names: &HashMap<i64, String>) -> Option<Match> {
    let game: Game = serde_json::from_value(game).ok()?;
    let [player] = game.participants.as_slice() else { return None };
    let stats = &player.stats;
    let is_arena = game.mode == ARENA;
    Some(Match {
        started: game.creation,
        ended: game.creation + game.seconds * 1000 + LOADING,
        champion: names.get(&player.champion_id)?.clone(),
        kills: stats.kills,
        deaths: stats.deaths,
        assists: stats.assists,
        seconds: game.seconds,
        won: stats.win.filter(|_| !stats.game_ended_in_early_surrender),
        place: Some(stats.subteam_placement).filter(|place| is_arena && *place > 0),
        mode: game.mode,
        confirmed: true,
        champion_id: Some(player.champion_id),
        game: game.id.zip(player.number),
        queue: game.queue,
    })
}

#[derive(Deserialize)]
struct Champion {
    id: i64,
    name: String,
}

#[derive(Deserialize)]
struct History {
    games: Games,
}

#[derive(Deserialize)]
struct Games {
    games: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Game {
    #[serde(rename = "gameId")]
    id: Option<i64>,
    #[serde(rename = "gameCreation")]
    creation: i64,
    #[serde(rename = "gameDuration")]
    seconds: i64,
    #[serde(rename = "queueId")]
    queue: Option<i64>,
    #[serde(rename = "gameMode")]
    mode: String,
    participants: Vec<Participant>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Participant {
    #[serde(rename = "participantId")]
    number: Option<i64>,
    champion_id: i64,
    stats: Stats,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stats {
    kills: u32,
    deaths: u32,
    assists: u32,
    win: Option<bool>,
    subteam_placement: u32,
    game_ended_in_early_surrender: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: &[u8] =
        br#"[{"id":-1,"name":"None"},{"id":121,"name":"Kha'Zix","alias":"Khazix"}]"#;

    fn game(mode: &str, created: i64, stats: &str) -> String {
        format!(
            r#"{{"gameId":1,"gameCreation":{created},"gameDuration":600,"queueId":420,"gameMode":"{mode}",
                "participants":[{{"participantId":4,"championId":121,"stats":{{"kills":8,"deaths":3,"assists":12,{stats}}}}}]}}"#
        )
    }

    fn read(games: &[String]) -> Vec<Match> {
        let body = format!(r#"{{"accountId":1,"games":{{"games":[{}]}}}}"#, games.join(","));
        matches(body.as_bytes(), &names(NAMES).unwrap()).unwrap()
    }

    #[test]
    fn a_finished_match_has_its_champion_score_and_result() {
        let list = read(&[
            game("KIWI", 9_000_000, r#""win":false,"subteamPlacement":0"#),
            game("CLASSIC", 1_000_000, r#""win":true,"subteamPlacement":0"#),
        ]);
        assert_eq!(list.iter().map(|m| m.won).collect::<Vec<_>>(), [Some(true), Some(false)]);
        let first = &list[0];
        assert_eq!((first.champion.as_str(), first.champion_id), ("Kha'Zix", Some(121)));
        assert_eq!((first.kills, first.deaths, first.assists, first.seconds), (8, 3, 12, 600));
        assert_eq!((first.game, first.queue), (Some((1, 4)), Some(420)));
        assert_eq!((first.started, first.place), (1_000_000, None));
        assert!(first.holds(1_000_000 + 600_000 + 90_000), "the loading screen comes on top");
    }

    #[test]
    fn arena_has_a_place() {
        let list = read(&[game("CHERRY", 0, r#""win":true,"subteamPlacement":3"#)]);
        assert_eq!(list[0].place, Some(3));
    }

    #[test]
    fn a_remake_is_neither_won_nor_lost() {
        let list = read(&[game("KIWI", 0, r#""win":true,"gameEndedInEarlySurrender":true"#)]);
        assert_eq!(list[0].won, None);
    }

    #[test]
    fn a_match_whose_player_is_not_certain_is_left_out() {
        let two = game("KIWI", 0, r#""win":true"#)
            .replace(r#""participants":["#, r#""participants":[{"championId":121,"stats":{}},"#);
        let whole = game("KIWI", 5, r#""win":true"#);
        assert_eq!(read(&[two, whole]).len(), 1);
    }

    #[test]
    fn a_match_that_does_not_read_hides_no_other() {
        let whole = game("KIWI", 5, r#""win":true"#);
        let strange = r#"{"gameId":2,"gameMode":null}"#.to_owned();
        let negative = game("KIWI", 9, r#""win":true"#).replace("\"kills\":8", "\"kills\":-1");
        assert_eq!(read(&[strange, whole, negative]).len(), 1);
    }
}
