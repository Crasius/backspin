//! The match as the game itself tells it while it runs: Riot's Live Client Data API, one GET per
//! path a second (Riot's developer docs, Game Client API; the sample files they link give the
//! fields). Only what is shown is typed, and every field but a name may be missing.
//!
//! - **Who.** The list of players names each with the whole Riot ID (`Riot Tuxedo#TXC1`), an
//!   event with the game name alone. A name no player has is a tower, a minion or a monster.
//! - **When.** An event happened `gameTime - EventTime` before the answer came.
//! - **Runs.** The game's rule as far as times tell it: a kill at most 10 s after the one before
//!   goes on with the run, the fifth at most 30 s after the fourth; a run ends at five.
//! - **The queue** is not told, only the mode: a ranked match reads "Summoner's Rift" until the
//!   client says more ([`crate::client`]).

use backspin::prelude::*;
use kit_matches::{Detail, Kda, Kill, Match, Outcome, Part, Player, Stat, Team, Thing};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::kept;

const ME: &str = "/liveclientdata/activeplayername";
const PLAYERS: &str = "/liveclientdata/playerlist";
const EVENTS: &str = "/liveclientdata/eventdata";
const STATS: &str = "/liveclientdata/gamestats";

/// The answers of a round, until the last one makes a match of them.
#[derive(Debug, Default)]
pub struct Bodies {
    me: Option<String>,
    players: Vec<Listed>,
    events: Vec<Event>,
}

impl Bodies {
    /// Takes an answer; the match, when it is the one with the game's clock, which is read last.
    pub fn take(&mut self, path: &str, body: &[u8], at: Time) -> Option<(Match, Detail)> {
        match path {
            ME => self.me = read(path, body),
            PLAYERS => self.players = read(path, body)?,
            EVENTS => self.events = read::<Events>(path, body)?.events,
            STATS => return self.seen(&read(path, body)?, at),
            _ => {}
        }
        None
    }

    fn seen(&self, stats: &Stats, at: Time) -> Option<(Match, Detail)> {
        // The practice tool is no match.
        if stats.mode == "PRACTICETOOL" {
            return None;
        }
        let me = self.me.as_ref().filter(|me| !me.is_empty())?;
        let own = self.players.iter().find(|player| player.is(me))?;
        let length = seconds(stats.time);
        let began = at - length;
        let ended = self.events.iter().find(|event| event.name == "GameEnd");
        let outcome = match ended.and_then(|event| event.result.as_deref()) {
            Some("Win") => Outcome::Won,
            Some("Lose") => Outcome::Lost,
            _ => Outcome::Running,
        };
        let kda = own.kda();
        let team: u32 = self.team(&own.team).map(|player| player.scores.kills).sum();
        let of = Match {
            who: own.champion(),
            mode: mode(&stats.mode),
            started: began,
            length,
            outcome,
            kda,
            items: own.build(),
            stats: numbers(own.scores.minions, length, kda, team),
            ..Match::default()
        };
        Some((of, Detail { teams: self.teams(own, stats), kills: self.kills(own, began) }))
    }

    fn team<'a>(&'a self, side: &'a str) -> impl Iterator<Item = &'a Listed> {
        self.players.iter().filter(move |player| player.team == side)
    }

    fn teams(&self, own: &Listed, stats: &Stats) -> Vec<Team> {
        let team = |name: Text, players: Vec<&Listed>| {
            let mut players = players;
            players.sort_by_key(|player| player.place());
            let row = |player: &&Listed| Player {
                name: player.name().to_owned(),
                who: player.champion(),
                kda: player.kda(),
                line: format!("{} CS", player.scores.minions),
                items: player.build(),
                is_user: std::ptr::eq(*player, own),
            };
            Team { name: name.in_english().to_owned(), players: players.iter().map(row).collect() }
        };
        if stats.mode == "CHERRY" {
            // In Arena two play together, and the list does not say who.
            return vec![team(kept::PLAYERS, self.players.iter().collect())];
        }
        let mut sides = [("ORDER", kept::BLUE), ("CHAOS", kept::RED)];
        if own.team == "CHAOS" {
            sides.reverse();
        }
        let teams = sides.map(|(side, name)| team(name, self.team(side).collect()));
        teams.into_iter().filter(|team| !team.players.is_empty()).collect()
    }

    fn kills(&self, own: &Listed, began: Time) -> Vec<Kill> {
        let player = |name: &str| self.players.iter().find(|player| player.is(name));
        let is_own = |name: &str| own.is(name);
        let mut kills = Vec::new();
        for event in self.events.iter().filter(|event| event.name == "ChampionKill") {
            let part = match () {
                () if is_own(&event.killer) => Part::Kill,
                () if is_own(&event.victim) => Part::Death,
                () if event.helpers.iter().any(|name| is_own(name)) => Part::Assist,
                () => continue,
            };
            let Some(victim) = player(&event.victim).map(Listed::champion) else { continue };
            let clock = seconds(event.time);
            kills.push(Kill {
                at: began + clock,
                clock,
                part,
                killer: player(&event.killer).map(Listed::champion),
                victim,
                helpers: event
                    .helpers
                    .iter()
                    .filter_map(|name| player(name))
                    .map(Listed::champion)
                    .collect(),
                ..Kill::default()
            });
        }
        name_runs(&mut kills);
        kills
    }
}

/// Numbers the user's kills by their runs (module doc, Runs).
pub fn name_runs(kills: &mut [Kill]) {
    kills.sort_by_key(|kill| kill.clock);
    let mut last: Option<(Span, u8)> = None;
    for kill in kills.iter_mut().filter(|kill| kill.part == Part::Kill) {
        kill.nth = match last {
            Some((at, 4)) if kill.clock - at <= secs(30) => 5,
            Some((at, nth @ 1..=3)) if kill.clock - at <= secs(10) => nth + 1,
            _ => 1,
        };
        let name = match kill.nth {
            2 => kept::DOUBLE,
            3 => kept::TRIPLE,
            4 => kept::QUADRA,
            5 => kept::PENTA,
            _ => {
                kill.run.clear();
                last = Some((kill.clock, kill.nth));
                continue;
            }
        };
        name.in_english().clone_into(&mut kill.run);
        last = Some((kill.clock, kill.nth));
    }
}

/// The numbers beside the score: minions, and how much of the team's kills the user was in.
pub fn numbers(minions: u32, length: Span, kda: Kda, team_kills: u32) -> Vec<Stat> {
    let mut numbers = vec![Stat::new(minions, kept::MINIONS)];
    if length >= mins(5) {
        let a_minute = f64::from(minions) * 60.0 / length.secs();
        numbers.push(Stat::new(format!("{a_minute:.1}"), kept::MINIONS_A_MINUTE));
    }
    if let Some(part) = ((kda.kills + kda.assists) * 100).checked_div(team_kills) {
        numbers.push(Stat::new(format!("{} %", part.min(100)), kept::PARTICIPATION));
    }
    numbers
}

/// A mode as players call it; one we do not know as the game does.
pub fn mode(id: &str) -> String {
    let name = match id {
        "CLASSIC" => kept::RIFT,
        "SWIFTPLAY" => kept::SWIFTPLAY,
        "KIWI" => kept::MAYHEM,
        "CHERRY" => kept::ARENA,
        "ONEFORALL" => kept::ONE_FOR_ALL,
        "ULTBOOK" => kept::SPELLBOOK,
        "NEXUSBLITZ" => kept::NEXUS_BLITZ,
        "TUTORIAL" => kept::TUTORIAL,
        other => return other.to_owned(),
    };
    name.in_english().to_owned()
}

/// A champion by the name Riot's data has for it (`MonkeyKing`), read `Wukong`.
pub fn champion(id: &str, name: &str) -> Thing {
    Thing::new(format!("champion-{}", plain(id)), name)
}

pub fn item(id: i64, name: &str) -> Thing {
    Thing::new(format!("item-{id}"), name)
}

/// The letters and digits of an id, small: the sources write some in more than one way.
fn plain(id: &str) -> String {
    id.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase()
}

/// Whether two names are of one player: an event names them without the tag.
fn is_one(whole: &str, name: &str) -> bool {
    !name.is_empty()
        && (whole == name || whole.rsplit_once('#').is_some_and(|(own, _)| own == name))
}

#[expect(clippy::cast_possible_truncation, reason = "a match is far shorter than 2^63 ms")]
fn seconds(seconds: f64) -> Span {
    millis((seconds * 1000.0).round() as i64)
}

fn read<T: DeserializeOwned>(path: &str, body: &[u8]) -> Option<T> {
    let read = serde_json::from_slice(body);
    read.inspect_err(|error| warn(format!("{path} has another form than expected: {error}"))).ok()
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Listed {
    champion_name: String,
    raw_champion_name: String,
    riot_id: String,
    summoner_name: String,
    team: String,
    position: String,
    scores: Scores,
    items: Vec<Item>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Scores {
    kills: u32,
    deaths: u32,
    assists: u32,
    #[serde(rename = "creepScore")]
    minions: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Item {
    #[serde(rename = "itemID")]
    id: i64,
    display_name: String,
    consumable: bool,
    slot: u32,
}

/// The slot of the ward, which is no part of a build.
const WARD: u32 = 6;

impl Listed {
    fn is(&self, name: &str) -> bool {
        is_one(&self.riot_id, name) || is_one(&self.summoner_name, name)
    }

    fn name(&self) -> &str {
        let whole = if self.riot_id.is_empty() { &self.summoner_name } else { &self.riot_id };
        whole.rsplit_once('#').map_or(whole, |(name, _)| name)
    }

    fn champion(&self) -> Thing {
        let raw = self.raw_champion_name.rsplit('_').next().unwrap_or_default();
        champion(if raw.is_empty() { &self.champion_name } else { raw }, &self.champion_name)
    }

    fn kda(&self) -> Kda {
        Kda::new(self.scores.kills, self.scores.deaths, self.scores.assists)
    }

    fn build(&self) -> Vec<Thing> {
        let mut items: Vec<&Item> =
            self.items.iter().filter(|item| !item.consumable && item.slot != WARD).collect();
        items.sort_by_key(|own| own.slot);
        items.into_iter().map(|own| item(own.id, &own.display_name)).collect()
    }

    /// From the top lane to the support.
    fn place(&self) -> usize {
        let places = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY"];
        places.iter().position(|place| *place == self.position).unwrap_or(places.len())
    }
}

#[derive(Debug, Deserialize)]
struct Stats {
    #[serde(rename = "gameMode", default)]
    mode: String,
    #[serde(rename = "gameTime")]
    time: f64,
}

#[derive(Debug, Deserialize)]
struct Events {
    #[serde(rename = "Events", default)]
    events: Vec<Event>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Event {
    #[serde(rename = "EventName")]
    name: String,
    #[serde(rename = "EventTime")]
    time: f64,
    #[serde(rename = "KillerName")]
    killer: String,
    #[serde(rename = "VictimName")]
    victim: String,
    #[serde(rename = "Assisters")]
    helpers: Vec<String>,
    result: Option<String>,
}
