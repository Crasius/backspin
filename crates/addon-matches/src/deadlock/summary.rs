//! What a Deadlock match was, from Valve's summary of it. The game keeps none on this PC, so it
//! comes from deadlock-api.com, a service of the community, by the match's number alone: no
//! account, no name of the user and no clip leave this PC. The lists of the heroes and of the items
//! ([`super::shop`]) are asked for in the languages they are shown in. Which of the players is the user is found here, by
//! the accounts the game keeps files of.

use std::collections::BTreeMap;

use bsp_cloud::http;
use serde::{Deserialize, Serialize};

use super::shop::Items;
use crate::build::Build;
use crate::feeds::{Feed, Fight};

/// The service (module doc).
const SERVICE: &str = "https://api.deadlock-api.com/v1";
/// Street Brawl, as the game counts its modes.
const BRAWL: i64 = 4;
/// How long the match's clock stands still between two rounds of Street Brawl, in milliseconds,
/// when the log does not tell (measured on a real match).
const BREAK: i64 = 5_000;
/// The longest such break that is believed (our own).
const MOST_BREAK: i64 = 20_000;

/// How the user's match went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// The game's number of the user's hero.
    pub hero: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub is_brawl: bool,
    /// The match's own time.
    pub seconds: i64,
    /// `None` for a match the game did not score.
    pub won: Option<bool>,
    /// The rounds the user's team won and lost; `None` in a mode without rounds.
    pub rounds: Option<(usize, usize)>,
    /// The best player of the match.
    pub is_mvp: bool,
    /// Whether the user's items are told by name; not in a file from before they were kept.
    #[serde(default)]
    pub has_items: bool,
}

/// A hero, as the service lists them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hero {
    pub name: String,
    /// The names of its pictures in the game's package ([`super::art`]).
    pub small: String,
    pub card: String,
    pub ground: String,
}

/// The longest match and round, and the latest start, that are believed, in seconds (our own).
const DAY: i64 = 86_400;
const LAST_START: i64 = 100_000_000_000;

/// The heroes by number, in one language.
pub type Heroes = BTreeMap<i64, Hero>;

/// A GET of the service.
pub fn ask(path: &str) -> Result<Vec<u8>, String> {
    let answer = http::agent(true).get(format!("{SERVICE}{path}")).call();
    let mut answer =
        answer.map_err(|error| http::transport_error("Deadlock", &error).to_string())?;
    if answer.status() != 200 {
        return Err(format!("status {}", answer.status().as_u16()));
    }
    answer.body_mut().read_to_vec().map_err(|error| error.to_string())
}

/// The service's path of the match `id`.
pub fn path(id: i64) -> String {
    format!("/matches/{id}/metadata")
}

pub type Get<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

/// The service's word for the language `tag`.
pub fn spoken(tag: &str) -> &'static str {
    match tag {
        "de" => "german",
        "es" => "latam",
        _ => "english",
    }
}

/// The heroes in the language `tag`.
pub fn heroes(get: Get<'_>, tag: &str) -> Result<Heroes, String> {
    let spoken = spoken(tag);
    let list = get(&format!("/assets/heroes?only_active=true&language={spoken}"))?;
    let list: Vec<Listed> = serde_json::from_slice(&list).map_err(|error| error.to_string())?;
    // ".../heroes/archer_sm.png" is "archer_sm" in the package.
    let picture = |url: Option<String>| {
        let name = url.as_deref()?.rsplit('/').next()?.strip_suffix(".png")?;
        let is_name = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        name.bytes().all(is_name).then(|| name.to_owned())
    };
    let hero = |of: Listed| {
        let pictures = of.images;
        let hero = Hero {
            name: of.name,
            small: picture(pictures.icon_image_small).unwrap_or_default(),
            card: picture(pictures.icon_hero_card).unwrap_or_default(),
            ground: picture(pictures.background_image).unwrap_or_default(),
        };
        (of.id, hero)
    };
    Ok(list.into_iter().map(hero).collect())
}

#[derive(Deserialize)]
struct Listed {
    id: i64,
    name: String,
    #[serde(default)]
    images: Pictures,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Pictures {
    icon_image_small: Option<String>,
    icon_hero_card: Option<String>,
    background_image: Option<String>,
}

/// The match in the service's answer `text`, for the first of `accounts` that played it, and the
/// user's kills and deaths in milliseconds after its start. `length` is how long it ran by the
/// log, in milliseconds. `None` when it does not read or the user was not in it.
pub fn read(
    text: &[u8],
    accounts: &[i64],
    length: Option<i64>,
    (heroes, items): (&Heroes, &Items),
) -> Option<(Summary, Feed, i64)> {
    let told: Told = serde_json::from_slice(text).ok()?;
    let of = told.match_info;
    if !of.is_sound() {
        return None;
    }
    let player = |account: &i64| of.players.iter().find(|player| player.account_id == *account);
    let me = accounts.iter().find_map(player)?;
    let rounds = &of.street_brawl_rounds;
    let own = rounds.iter().filter(|round| round.winning_team == me.team).count();
    let is_scored = !of.not_scored;
    let summary = Summary {
        hero: me.hero_id,
        kills: me.kills,
        deaths: me.deaths,
        assists: me.assists,
        is_brawl: of.game_mode == BRAWL,
        seconds: of.duration_s,
        won: is_scored.then_some(of.winning_team == me.team),
        rounds: (!rounds.is_empty()).then(|| (own, rounds.len() - own)),
        is_mvp: me.mvp_rank == Some(1),
        has_items: me.items.iter().all(|one| items.contains_key(&one.item_id)),
    };
    let hero = |slot: i64| {
        of.players.iter().find(|player| player.slot == slot).map(|player| player.hero_id)
    };
    let clock = clock(&of, length);
    let mut fights = Vec::new();
    for player in &of.players {
        for death in &player.death_details {
            let kind = match () {
                () if player.slot == me.slot => "death",
                () if death.killer_player_slot == me.slot => "kill",
                () => continue,
            };
            fights.push(Fight {
                at: clock(death.game_time_s * 1000),
                kind: kind.to_owned(),
                killer: hero(death.killer_player_slot),
                victim: player.hero_id,
                // The summary does not tell who helped.
                assists: Vec::new(),
            });
        }
    }
    fights.sort_by_key(|fight| fight.at);
    let ids = fights.iter().flat_map(|fight| fight.killer.into_iter().chain([fight.victim]));
    let names = ids.filter_map(|id| Some((id, heroes.get(&id)?.name.clone()))).collect();
    let had = me.items.iter().filter(|one| one.sold_time_s == 0).filter_map(|one| {
        let item = items.get(&one.item_id)?.as_ref()?;
        Some((one.item_id, item.name.clone()))
    });
    let damage = me.stats.last().map_or(0, |last| last.player_damage);
    let feed = Feed { names, fights, build: Some(Build::of(damage, had)) };
    Some((summary, feed, of.start_time * 1000))
}

/// From the match's own time to the time that passed since it began, both in milliseconds: in
/// Street Brawl the match's clock stands still between two rounds. Every round has the same time
/// to buy before it, which the rounds' own lengths leave out.
fn clock(of: &Info, length: Option<i64>) -> impl Fn(i64) -> i64 {
    let count = i64::try_from(of.street_brawl_rounds.len()).unwrap_or_default();
    let played: i64 = of.street_brawl_rounds.iter().map(|round| round.round_duration_s).sum();
    let buys = if count > 0 { (of.duration_s - played) * 1000 / count } else { 0 };
    let told =
        length.filter(|_| count > 1).map(|length| (length - of.duration_s * 1000) / (count - 1));
    let stands = told.filter(|stands| (0..=MOST_BREAK).contains(stands)).unwrap_or(BREAK);
    let mut end = 0;
    let ends: Vec<i64> = of
        .street_brawl_rounds
        .iter()
        .map(|round| {
            end += buys + round.round_duration_s * 1000;
            end
        })
        .collect();
    move |at| {
        // The kill that ends a round is still of it, though both are told in whole seconds.
        let over = ends.iter().filter(|end| at > **end + 1000).count();
        at + stands * i64::try_from(over).unwrap_or_default()
    }
}

#[derive(Deserialize)]
struct Told {
    match_info: Info,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Info {
    duration_s: i64,
    start_time: i64,
    winning_team: i64,
    game_mode: i64,
    not_scored: bool,
    players: Vec<Player>,
    street_brawl_rounds: Vec<Round>,
}

impl Info {
    /// Whether its times are such as a match can have: they are reckoned with.
    fn is_sound(&self) -> bool {
        let rounds = self.street_brawl_rounds.iter().map(|round| round.round_duration_s);
        let deaths = self.players.iter().flat_map(|player| &player.death_details);
        let mut times = rounds.chain(deaths.map(|death| death.game_time_s));
        (0..LAST_START).contains(&self.start_time)
            && (0..=DAY).contains(&self.duration_s)
            && times.all(|time| (0..=DAY).contains(&time))
    }
}

#[derive(Deserialize)]
struct Player {
    account_id: i64,
    #[serde(rename = "player_slot")]
    slot: i64,
    team: i64,
    hero_id: i64,
    #[serde(default)]
    kills: i64,
    #[serde(default)]
    deaths: i64,
    #[serde(default)]
    assists: i64,
    #[serde(default)]
    mvp_rank: Option<i64>,
    #[serde(default)]
    death_details: Vec<Death>,
    #[serde(default)]
    stats: Vec<Stats>,
    #[serde(default)]
    items: Vec<Bought>,
}

/// An item or an ability; one that was sold, or that went into a better one, has the time of it.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Bought {
    item_id: i64,
    sold_time_s: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Death {
    game_time_s: i64,
    killer_player_slot: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Stats {
    player_damage: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Round {
    round_duration_s: i64,
    winning_team: i64,
}

#[cfg(test)]
pub mod tests {
    use super::super::shop::tests::shop;
    use super::*;

    /// A real match of Street Brawl, with made-up accounts and only what is read.
    pub const MATCH: &str = r#"{"match_info": {
        "duration_s": 549, "start_time": 1798314295, "winning_team": 0, "game_mode": 4,
        "not_scored": false,
        "street_brawl_rounds": [
            {"round_duration_s": 184, "winning_team": 0},
            {"round_duration_s": 86, "winning_team": 0},
            {"round_duration_s": 144, "winning_team": 0}],
        "players": [
            {"account_id": 11, "player_slot": 1, "team": 0, "hero_id": 17, "kills": 5,
             "deaths": 0, "assists": 7, "mvp_rank": 1,
             "stats": [{"player_damage": 900}, {"player_damage": 11608}],
             "items": [{"item_id": 8, "sold_time_s": 386}, {"item_id": 7, "sold_time_s": 0},
                       {"item_id": 9, "sold_time_s": 0}, {"item_id": 8, "game_time_s": 400}]},
            {"account_id": 12, "player_slot": 5, "team": 1, "hero_id": 52, "mvp_rank": null,
             "death_details": [
                {"game_time_s": 354, "killer_player_slot": 1},
                {"game_time_s": 187, "killer_player_slot": 1},
                {"game_time_s": 200, "killer_player_slot": 2}]},
            {"account_id": 13, "player_slot": 6, "team": 1, "hero_id": 69,
             "death_details": [
                {"game_time_s": 219, "killer_player_slot": 1},
                {"game_time_s": 471, "killer_player_slot": 1}]},
            {"account_id": 14, "player_slot": 7, "team": 1, "hero_id": 72,
             "death_details": [{"game_time_s": 335, "killer_player_slot": 1}]}]}}"#;

    pub fn heroes() -> Heroes {
        let hero = |name: &str| Hero {
            name: name.to_owned(),
            small: format!("{name}_sm"),
            card: format!("{name}_card"),
            ground: format!("{name}_bg"),
        };
        [(17, hero("Talon")), (52, hero("Mirage"))].into()
    }

    #[test]
    fn a_match_is_told_for_the_user_alone() {
        let read = |accounts: &[i64]| read(MATCH.as_bytes(), accounts, None, (&heroes(), &shop()));
        let (summary, feed, start) = read(&[99, 11]).unwrap();
        let expected = Summary {
            hero: 17,
            kills: 5,
            deaths: 0,
            assists: 7,
            is_brawl: true,
            seconds: 549,
            won: Some(true),
            rounds: Some((3, 0)),
            is_mvp: true,
            has_items: true,
        };
        assert_eq!((summary, start), (expected, 1_798_314_295_000));
        let build = feed.build.unwrap();
        assert_eq!(build.damage().as_deref(), Some("11.6k damage"));
        assert_eq!(build.items().collect::<Vec<_>>(), [7, 8], "neither the sold nor the ability");
        let nothing = Items::new();
        let bare = super::read(MATCH.as_bytes(), &[11], None, (&heroes(), &nothing)).unwrap();
        assert!(!bare.0.has_items, "they are asked for");
        assert_eq!(feed.names.into_values().collect::<Vec<_>>(), ["Talon", "Mirage"]);
        let (other, feed, _) = read(&[12]).unwrap();
        assert_eq!((other.won, other.rounds), (Some(false), Some((0, 3))));
        assert!(feed.fights.iter().all(|fight| fight.kind == "death"));
        assert!(read(&[99]).is_none(), "no account of this PC played it");
        assert!(super::read(b"<html>", &[11], None, (&heroes(), &shop())).is_none());
    }

    /// The times Backspin saw the same five kills on the screen, in milliseconds after the start
    /// of the match by the game's log.
    #[test]
    fn each_kill_lies_where_the_screen_showed_it() {
        let seen = [188_221, 219_720, 340_816, 359_616, 482_321];
        for length in [Some(559_000), None, Some(9_000_000)] {
            let (_, feed, _) = read(MATCH.as_bytes(), &[11], length, (&heroes(), &shop())).unwrap();
            let kills: Vec<i64> = feed.fights.iter().map(|fight| fight.at).collect();
            assert_eq!(kills, [187_000, 219_000, 340_000, 359_000, 481_000]);
            for (seen, at) in seen.iter().zip(kills) {
                assert!((0..=1_500).contains(&(seen - at)), "{seen} is not {at}");
            }
        }
    }

    #[test]
    fn a_match_that_was_not_scored_has_no_result() {
        let text = MATCH.replace(r#""not_scored": false"#, r#""not_scored": true"#);
        let (summary, ..) = read(text.as_bytes(), &[11], None, (&heroes(), &shop())).unwrap();
        assert_eq!(summary.won, None);
    }

    #[test]
    fn times_no_match_can_have_are_not_read() {
        let huge = i64::MAX.to_string();
        for part in ["\"duration_s\": 549", "\"round_duration_s\": 184", "\"game_time_s\": 187"] {
            let (name, _) = part.split_once(": ").unwrap();
            let text = MATCH.replace(part, &format!("{name}: {huge}"));
            assert!(read(text.as_bytes(), &[11], None, (&heroes(), &shop())).is_none(), "{name}");
        }
    }

    #[test]
    fn a_hero_has_the_names_of_its_pictures_in_the_game() {
        let get = |path: &str| {
            assert!(path.ends_with("language=english"), "{path}");
            Ok(br#"[{"id": 17, "name": "Grey Talon", "images": {
                "icon_image_small": "https://x.example/heroes/archer_sm.png",
                "icon_hero_card": "https://x.example/heroes/..%5Cevil.png"}}]"#
                .to_vec())
        };
        let heroes = super::heroes(&get, "en").unwrap();
        let hero = &heroes[&17];
        assert_eq!((hero.name.as_str(), hero.small.as_str()), ("Grey Talon", "archer_sm"));
        assert_eq!((hero.card.as_str(), hero.ground.as_str()), ("", ""));
    }
}
