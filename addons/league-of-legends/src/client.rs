//! The finished matches as the League client on this PC lists them: the queue, the damage, a
//! remake, the place in Arena and matches played before the add-on was there. Only when the user
//! switched it on: Riot does not support the client's local API for other programs, so a field
//! that is missing leaves out a match and nothing else.
//!
//! The client writes a `lockfile` into its folder while it runs, with its port on this PC and a
//! password for this run. The password goes into the request's header and nowhere else: no log
//! line and no saved value holds it. Lists are read, nothing is sent or changed.
//!
//! Based on Nolardz' work in GitHub pull request 9.

use std::collections::{BTreeMap, BTreeSet};

use backspin::prelude::*;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use kit_matches::{Detail, Kda, Match, Outcome, Player, Stat, Team, Thing};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{kept, live};

/// The folder of the client.
pub const FOLDER: &str = "riot:league_of_legends";
/// Riot's root for the servers its programs open on this PC.
const ROOT: &str = include_str!("../../../crates/game-league/src/riotgames.pem");
/// How long after it was made a match may begin: its loading screen (our own bound).
const LOADING: Span = mins(5);
/// How many of the client's numbers are kept; it lists twenty matches at a time.
const MOST_READ: usize = 200;

/// The matches that were read, by the client's own numbers.
#[data]
#[derive(Default)]
pub struct Read {
    numbers: BTreeSet<i64>,
}

impl Read {
    pub fn newest(&self) -> Option<i64> {
        self.numbers.last().copied()
    }

    pub fn add(&mut self, numbers: impl Iterator<Item = i64>) {
        self.numbers.extend(numbers);
        while self.numbers.len() > MOST_READ {
            self.numbers.pop_first();
        }
    }
}

/// A match the client told.
pub struct Told {
    pub number: i64,
    pub of: Match,
    pub detail: Detail,
}

/// Where the client answers, and with what header.
struct Client {
    port: u16,
    login: String,
}

impl Client {
    async fn find() -> Result<Self> {
        let lockfile = files::read(FOLDER, "lockfile").await;
        let lockfile = lockfile.context(t!("no_client"))?;
        Self::read(&String::from_utf8_lossy(&lockfile)).context("The lockfile did not read")
    }

    /// `name:pid:port:password:protocol`.
    fn read(lockfile: &str) -> Option<Self> {
        let parts: Vec<&str> = lockfile.trim().split(':').collect();
        let [_name, _pid, port, password, "https"] = parts.as_slice() else { return None };
        let port = port.parse().ok().filter(|port| *port > 0)?;
        Some(Self { port, login: format!("Basic {}", BASE64.encode(format!("riot:{password}"))) })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let address = format!("https://127.0.0.1:{}{path}", self.port);
        let reply = http::get(address).root(ROOT).header("Authorization", &self.login).await?;
        reply.json()
    }
}

/// The matches the client lists and `read` does not know.
pub async fn matches(read: &Read) -> Result<Vec<Told>> {
    let client = Client::find().await?;
    let me: Account = client.get("/lol-summoner/v1/current-summoner").await?;
    // It goes into an address.
    if !me.puuid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("The client's id of the player has another form than expected");
    }
    let path = format!("/lol-match-history/v1/products/lol/{}/matches", me.puuid);
    let History { games } = client.get(&path).await?;
    let new: Vec<Game> = games
        .games
        .into_iter()
        .filter_map(|game| serde_json::from_value(game).ok())
        .filter(|game: &Game| !read.numbers.contains(&game.id))
        .collect();
    if new.is_empty() {
        return Ok(Vec::new());
    }
    let champions: Vec<Named> =
        client.get("/lol-game-data/assets/v1/champion-summary.json").await?;
    let items: Vec<Named> = client.get("/lol-game-data/assets/v1/items.json").await?;
    let shelf = Shelf {
        champions: champions.into_iter().map(|own| (own.id, own)).collect(),
        items: items.into_iter().map(|own| (own.id, own.name)).collect(),
    };
    let mut told = Vec::new();
    for short in new {
        // The list holds the player alone, the match itself all ten.
        let whole = client.get(&format!("/lol-match-history/v1/games/{}", short.id)).await;
        let whole: Option<Game> = whole.ok();
        told.extend(shelf.told(&short, whole.as_ref()));
    }
    Ok(told)
}

/// The names of the game's things in the client's language.
struct Shelf {
    champions: BTreeMap<i64, Named>,
    items: BTreeMap<i64, String>,
}

impl Shelf {
    fn told(&self, short: &Game, whole: Option<&Game>) -> Option<Told> {
        // A list that names more than the player would give the score of another.
        let [own] = short.participants.as_slice() else { return None };
        let whole = whole.unwrap_or(short);
        let stats = &own.stats;
        let length = secs(short.seconds);
        let kills = |player: &&Participant| player.team == own.team;
        let team: u32 = whole.participants.iter().filter(kills).map(|one| one.stats.kills).sum();
        let team = if whole.participants.len() > 1 { team } else { 0 };
        let mut numbers = live::numbers(stats.minions(), length, stats.kda(), team);
        if stats.damage > 0 {
            numbers.push(Stat::new(in_thousands(stats.damage), kept::DAMAGE));
        }
        let outcome = match (stats.placement, stats.win) {
            _ if stats.remake => Outcome::Remake,
            (place @ 1.., win) if short.mode == "CHERRY" => {
                Outcome::Place { place, won: win == Some(true) }
            }
            (_, Some(true)) => Outcome::Won,
            (_, Some(false)) => Outcome::Lost,
            (_, None) => Outcome::Unknown,
        };
        let started = Time(short.created);
        let of = Match {
            who: self.champion(own.champion)?,
            mode: queue(short.queue)
                .map_or_else(|| live::mode(&short.mode), |own| own.in_english().into()),
            started,
            ended: started + length + LOADING,
            length,
            outcome,
            kda: stats.kda(),
            items: self.build(stats),
            stats: numbers,
            ..Match::default()
        };
        let detail = Detail { teams: self.teams(whole, own), kills: Vec::new() };
        Some(Told { number: short.id, of, detail })
    }

    fn champion(&self, id: i64) -> Option<Thing> {
        self.champions.get(&id).map(|own| live::champion(&own.alias, &own.name))
    }

    fn build(&self, stats: &Stats) -> Vec<Thing> {
        let ids = [stats.item0, stats.item1, stats.item2, stats.item3, stats.item4, stats.item5];
        let known = ids.into_iter().filter_map(|id| Some((id, self.items.get(&id)?)));
        known.map(|(id, name)| live::item(id, name)).collect()
    }

    fn teams(&self, whole: &Game, own: &Participant) -> Vec<Team> {
        if whole.participants.len() < 2 {
            return Vec::new();
        }
        let name = |of: &Participant| {
            let is_it = |who: &&Identity| who.number == of.number;
            let found = whole.identities.iter().find(is_it).map(|who| who.player.name());
            found.unwrap_or_default().to_owned()
        };
        let player = |of: &Participant| Player {
            name: name(of),
            who: self.champion(of.champion).unwrap_or_default(),
            kda: of.stats.kda(),
            line: format!("{} CS", of.stats.minions()),
            items: self.build(&of.stats),
            is_user: of.number == own.number,
        };
        let team = |(side, name): (i64, Text)| Team {
            name: name.in_english().to_owned(),
            players: whole.participants.iter().filter(|of| of.team == side).map(player).collect(),
        };
        let mut sides = [(100, kept::BLUE), (200, kept::RED)];
        if own.team == 200 {
            sides.reverse();
        }
        let teams = sides.into_iter().map(team);
        teams.filter(|team| !team.players.is_empty()).collect()
    }
}

/// The queue as players call it, by Riot's list
/// (<https://static.developer.riotgames.com/docs/lol/queues.json>); `None` for one whose mode
/// says it itself, or that we do not know.
fn queue(id: i64) -> Option<Text> {
    Some(match id {
        0 => kept::CUSTOM,
        400 | 430 => kept::NORMAL,
        420 => kept::RANKED_SOLO,
        440 => kept::RANKED_FLEX,
        480 => kept::SWIFTPLAY,
        490 => kept::QUICKPLAY,
        700 => kept::CLASH,
        830..=850 | 870..=890 => kept::BOTS,
        _ => return None,
    })
}

/// `32.4k`.
fn in_thousands(count: u64) -> String {
    match count {
        ..1_000 => count.to_string(),
        _ => format!("{}.{}k", count / 1_000, count % 1_000 / 100),
    }
}

#[derive(Deserialize)]
struct Account {
    puuid: String,
}

#[derive(Deserialize)]
struct Named {
    id: i64,
    name: String,
    #[serde(default)]
    alias: String,
}

#[derive(Deserialize)]
struct History {
    games: Games,
}

#[derive(Deserialize)]
struct Games {
    /// Each read by itself: one that does not read hides no other.
    games: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Game {
    #[serde(rename = "gameId")]
    id: i64,
    #[serde(rename = "gameCreation")]
    created: i64,
    #[serde(rename = "gameDuration")]
    seconds: i64,
    #[serde(rename = "queueId", default)]
    queue: i64,
    #[serde(rename = "gameMode")]
    mode: String,
    participants: Vec<Participant>,
    #[serde(rename = "participantIdentities", default)]
    identities: Vec<Identity>,
}

#[derive(Deserialize)]
struct Participant {
    #[serde(rename = "participantId", default)]
    number: i64,
    #[serde(rename = "championId")]
    champion: i64,
    #[serde(rename = "teamId", default)]
    team: i64,
    stats: Stats,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stats {
    kills: u32,
    deaths: u32,
    assists: u32,
    win: Option<bool>,
    #[serde(rename = "subteamPlacement")]
    placement: u8,
    #[serde(rename = "gameEndedInEarlySurrender")]
    remake: bool,
    #[serde(rename = "totalDamageDealtToChampions")]
    damage: u64,
    total_minions_killed: u32,
    neutral_minions_killed: u32,
    item0: i64,
    item1: i64,
    item2: i64,
    item3: i64,
    item4: i64,
    item5: i64,
}

impl Stats {
    fn kda(&self) -> Kda {
        Kda::new(self.kills, self.deaths, self.assists)
    }

    fn minions(&self) -> u32 {
        self.total_minions_killed + self.neutral_minions_killed
    }
}

#[derive(Deserialize)]
struct Identity {
    #[serde(rename = "participantId")]
    number: i64,
    player: Person,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Person {
    game_name: String,
    summoner_name: String,
}

impl Person {
    fn name(&self) -> &str {
        if self.game_name.is_empty() { &self.summoner_name } else { &self.game_name }
    }
}
