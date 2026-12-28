//! Counter-Strike 2's matches, read from the game's own Game State Integration while the user
//! plays (Valve's documented feed, which the game posts to this PC only).
//!
//! - **What is asked for** ([`GAME`]): the map with its score, the player's side and the player's
//!   own kills, deaths and assists. The recorder's feed does not ask for those three, so the
//!   add-on has a file and a port of its own ([`feed`]) and leaves the recorder's alone.
//! - **Whose numbers.** While the user is dead the game posts the player they watch: only a post
//!   about the user's own account ([`Report::own`]) changes their numbers and their side.
//! - **One match** goes on while the map and the mode stay and nothing in it counts backwards
//!   ([`Games::see`]). Warm-up belongs to none.
//! - **The result** is known only when the game says the match is over; one the user left early
//!   keeps its last score and no result.

pub mod emblems;
pub mod feed;

use std::cmp::Ordering;
use std::path::PathBuf;
use std::{fs, io};

use bsp_integration::{Game, GsiDef, GsiTracker, GsiTrackerDef};
use bsp_model::event::Event;
use bsp_model::time::Timestamp;
use bsp_store::atomic::write_json;
use game_cs2::{Cs2Map, Cs2Mode, Cs2Provider, MapPhase, Team};
use serde::{Deserialize, Serialize};

/// How long after its last post a match may go on (our own: the way back after a disconnect).
const PAUSE: i64 = 10 * 60_000;
/// How long after a match's end a clip of it may still be saved, in milliseconds.
const AFTER: i64 = 60_000;
/// How old the file of a running match may be, in milliseconds.
const REWRITE: i64 = 60_000;

/// Counter-Strike 2 as this add-on's listener takes it (module doc).
pub static GAME: Game = Game {
    gsi: Some(GsiDef {
        install_dir: "Counter-Strike Global Offensive",
        config_dir: &["game", "csgo", "cfg"],
        config_dir_may_be_missing: false,
        launch_option: None,
        components: &["provider", "map", "player_id", "player_match_stats"],
        tracker: GsiTrackerDef::of::<NoTracker>(),
    }),
    ..Game::listed("cs2", "Counter-Strike 2", &["cs2.exe"], Some(730))
};

/// One post of the game, as far as this add-on reads it.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Report {
    provider: Option<Cs2Provider>,
    map: Option<Cs2Map>,
    player: Option<Player>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Player {
    steamid: Option<String>,
    name: Option<String>,
    team: Option<Team>,
    match_stats: Option<Stats>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
struct Stats {
    kills: i64,
    deaths: i64,
    assists: i64,
}

impl Report {
    /// The user's own side and numbers, when the post is about them (module doc).
    fn own(&self) -> Option<(Side, Stats, Option<&String>)> {
        let me = self.provider.as_ref()?.steamid.as_ref()?;
        let player = self.player.as_ref().filter(|player| player.steamid.as_ref() == Some(me))?;
        let side = match player.team? {
            Team::CounterTerrorists => Side::Ct,
            Team::Terrorists => Side::T,
            Team::Other => return None,
        };
        Some((side, player.match_stats?, player.name.as_ref()))
    }
}

/// The side the user plays on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Ct,
    T,
}

/// One match. Times are milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    pub started: i64,
    /// When it was last seen running.
    pub ended: i64,
    pub map: String,
    /// The mode as a clip's facets name it.
    pub mode: String,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    /// The side the user played on last.
    pub side: Side,
    /// The rounds the user's team won and lost; `None` in a mode without rounds.
    pub score: Option<(i64, i64)>,
    /// The game said that it is over.
    pub over: bool,
    /// The user's name in the game.
    #[serde(default)]
    pub player: Option<String>,
}

impl Played {
    /// How it ended for the user, when that is known.
    pub fn result(&self) -> Option<Ordering> {
        let (ours, theirs) = self.score.filter(|_| self.over)?;
        Some(ours.cmp(&theirs))
    }

    /// Whether a clip saved at `created` is from this match.
    pub fn holds(&self, created: i64) -> bool {
        (self.started..=self.ended + AFTER).contains(&created)
    }
}

/// The matches, in the order they were played, one JSON file each.
pub struct Games {
    folder: PathBuf,
    list: Vec<Played>,
    is_running: bool,
    /// The end the last match's file holds.
    written: i64,
}

impl Games {
    /// The matches kept in `folder`; a file that does not read is left alone and skipped.
    pub fn open(folder: PathBuf) -> Self {
        let files = fs::read_dir(&folder).into_iter().flatten().flatten().map(|file| file.path());
        let read = |path: PathBuf| match serde_json::from_slice(&fs::read(&path).ok()?) {
            Ok(played) => Some(played),
            Err(error) => {
                tracing::warn!("{} does not read: {error}", path.display());
                None
            }
        };
        let files = files.filter(|path| path.extension().is_some_and(|ext| ext == "json"));
        let mut list: Vec<Played> = files.filter_map(read).collect();
        list.sort_by_key(|played| played.started);
        Self { folder, list, is_running: false, written: 0 }
    }

    /// Where the matches are kept.
    pub fn folder(&self) -> &std::path::Path {
        &self.folder
    }

    /// Whether a match runs, as the last post said.
    pub fn is_running(&self) -> bool {
        self.is_running
    }

    /// Whether the running match was last heard of more than `longest` before `now`.
    pub fn is_silent(&self, now: i64, longest: i64) -> bool {
        self.is_running && self.list.last().is_some_and(|last| now - last.ended > longest)
    }

    /// When the last match was last heard of.
    pub fn last_ended(&self) -> Option<i64> {
        self.list.last().map(|last| last.ended)
    }

    pub fn all(&self) -> &[Played] {
        &self.list
    }

    /// The match a clip saved at `created` is from.
    pub fn of_clip(&self, created: i64) -> Option<&Played> {
        self.list.iter().rev().find(|played| played.holds(created))
    }

    /// Takes the post `report`, received at `now` (module doc).
    pub fn see(&mut self, report: &Report, now: i64) -> io::Result<()> {
        let map = report.map.as_ref().filter(|map| map.phase != Some(MapPhase::Warmup));
        let Some((map, name)) = map.and_then(|map| Some((map, map.name.clone()?))) else {
            // The menu, or the warm-up before the next match.
            return self.close();
        };
        let mode = map.match_mode();
        let is_over = map.phase == Some(MapPhase::Gameover);
        let own = report.own();
        let word = || map.mode.clone().unwrap_or_default();
        let mode_word = mode.on_a_clip().map_or_else(word, str::to_owned);
        let score = |side| rounds(map, mode, side);

        let goes_on = |last: &Played| {
            let is_same = last.map == name && last.mode == mode_word && now - last.ended <= PAUSE;
            let total = |score: Option<(i64, i64)>| score.map_or(0, |(ours, theirs)| ours + theirs);
            let counts_on = own.is_none_or(|(_, stats, _)| stats.deaths >= last.deaths)
                && total(score(last.side)) >= total(last.score);
            is_same && counts_on && (is_over || !last.over)
        };
        let last = self.list.pop_if(|last| goes_on(last));
        let mut played = match (last.clone(), own) {
            (Some(last), _) => last,
            // A match opens with the user's own numbers, and not on its last screen.
            (None, Some((side, ..))) if !is_over => Played {
                started: now,
                ended: now,
                map: name,
                mode: mode_word,
                kills: 0,
                deaths: 0,
                assists: 0,
                side,
                score: None,
                over: false,
                player: None,
            },
            _ => return self.close(),
        };
        if let Some((side, stats, player)) = own {
            played.player = player.cloned().or(played.player);
            (played.side, played.kills) = (side, stats.kills);
            (played.deaths, played.assists) = (stats.deaths, stats.assists);
        }
        // At half time the sides change, and a watched player does not tell the user's new one.
        if own.is_some() || map.phase != Some(MapPhase::Intermission) {
            played.score = score(played.side);
        }
        if !played.over {
            played.ended = now;
        }
        played.over |= is_over;
        self.is_running = !played.over;
        let is_same = last.is_some_and(|last| Played { ended: played.ended, ..last } == played);
        self.list.push(played);
        if is_same && now - self.written < REWRITE { Ok(()) } else { self.write() }
    }

    /// The game shows no match, or posts nothing more: the last one is written as last seen.
    pub fn close(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.is_running) { self.write() } else { Ok(()) }
    }

    fn write(&mut self) -> io::Result<()> {
        let Some(last) = self.list.last() else { return Ok(()) };
        fs::create_dir_all(&self.folder)?;
        write_json(&self.folder.join(format!("{}.json", last.started)), last)?;
        self.written = last.ended;
        Ok(())
    }
}

/// `map` as players call it: "Dust2".
pub fn called(map: &str) -> String {
    let name = map.rsplit('/').next().unwrap_or(map);
    let name =
        ["de_", "cs_", "ar_"].iter().find_map(|kind| name.strip_prefix(kind)).unwrap_or(name);
    let mut letters = name.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect::<String>().replace('_', " ")
}

/// The name of the account Steam used last, from `users`, the text of its `loginusers.vdf`.
fn last_name(users: &str) -> Option<String> {
    let (mut name, mut newest) = (None, None);
    for line in users.lines() {
        // A line is `"key"		"value"`, and an account's time stands below its name.
        let mut parts = line.trim().splitn(4, '"').skip(1);
        let (Some(key), Some(rest)) = (parts.next(), parts.nth(1)) else { continue };
        let Some(value) = rest.strip_suffix('"') else { continue };
        if key.eq_ignore_ascii_case("PersonaName") {
            name = Some(value.replace("\\\"", "\"").replace("\\\\", "\\"));
        } else if key.eq_ignore_ascii_case("Timestamp") {
            newest = newest.max(value.parse::<i64>().ok().zip(name.take()));
        }
    }
    newest.map(|(_, name)| name)
}

/// The user's name on Steam, for a match the game's feed did not tell.
pub fn steam_name() -> Option<String> {
    let users = bsp_store::steam::steam_folder()?.join("config").join("loginusers.vdf");
    last_name(&fs::read_to_string(users).ok()?)
}

/// The rounds `side` won and lost on `map`; `None` in a mode that plays none.
fn rounds(map: &Cs2Map, mode: Cs2Mode, side: Side) -> Option<(i64, i64)> {
    if matches!(mode, Cs2Mode::Deathmatch | Cs2Mode::ArmsRace) {
        return None;
    }
    let (ct, t) = (map.team_ct.as_ref()?.score?, map.team_t.as_ref()?.score?);
    Some(if side == Side::Ct { (ct, t) } else { (t, ct) })
}

/// The listener's tracker: this add-on reads the posts itself and derives no event.
#[derive(Debug, Default)]
pub struct NoTracker(Vec<Event>);

impl GsiTracker for NoTracker {
    type Payload = Report;

    fn feed(&mut self, _: &Report, _: Timestamp) -> std::vec::Drain<'_, Event> {
        self.0.drain(..)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    /// A post on `de_nuke` about the account `who`, the user's being "me".
    pub fn post(
        (mode, phase): (&str, &str),
        (who, team): (&str, &str),
        (kills, deaths, assists): (i64, i64, i64),
        (ct, t): (i64, i64),
    ) -> Report {
        serde_json::from_value(serde_json::json!({
            "provider": { "appid": 730, "steamid": "me" },
            "map": {
                "mode": mode, "name": "de_nuke", "phase": phase,
                "team_ct": { "score": ct }, "team_t": { "score": t }
            },
            "player": {
                "steamid": who, "team": team,
                "match_stats": {
                    "kills": kills, "deaths": deaths, "assists": assists, "mvps": 0, "score": 9
                }
            }
        }))
        .unwrap()
    }

    const LIVE: (&str, &str) = ("competitive", "live");
    const OVER: (&str, &str) = ("competitive", "gameover");

    fn games(name: &str) -> Games {
        let folder = std::env::temp_dir().join(format!("bsp-cs2-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        Games::open(folder)
    }

    #[test]
    fn the_name_is_of_the_account_steam_used_last() {
        let user = |name: &str, used: i64| {
            format!(
                "\t\"7656\"\n\t{{\n\t\t\"AccountName\"\t\t\"login\"\n\t\t\"PersonaName\"\t\t\"{name}\"\n\t\t\"timestamp\"\t\t\"{used}\"\n\t}}\n"
            )
        };
        let users = [user("Old", 7), user(r#"A \"b\""#, 30), user("Other", 9)].concat();
        assert_eq!(last_name(&users).as_deref(), Some(r#"A "b""#));
        assert_eq!(last_name("\"users\"\n{\n}"), None);
    }

    #[test]
    fn a_map_reads_as_players_call_it() {
        assert_eq!(
            ["de_dust2", "cs_office", "ar_pool_day"].map(called),
            ["Dust2", "Office", "Pool day"]
        );
        assert_eq!(called("workshop/12/aim_botz"), "Aim botz");
    }

    #[test]
    fn a_match_keeps_the_users_own_numbers_and_ends_with_its_result() {
        let mut games = games("result");
        let warmup = post(("competitive", "warmup"), ("me", "CT"), (9, 9, 9), (0, 0));
        games.see(&warmup, 0).unwrap();
        assert!(!games.is_running() && games.list.is_empty(), "warm-up belongs to no match");
        games.see(&post(LIVE, ("me", "CT"), (3, 1, 0), (2, 1)), MIN).unwrap();
        // Dead: the game posts the teammate they watch.
        games.see(&post(LIVE, ("mate", "CT"), (30, 0, 9), (3, 1)), 2 * MIN).unwrap();
        assert!(games.is_running());
        assert_eq!((games.list[0].kills, games.list[0].score), (3, Some((3, 1))));
        // After half time the user plays the other side, and the scores move with the teams.
        let half = post(("competitive", "intermission"), ("mate", "T"), (0, 0, 0), (4, 8));
        games.see(&half, 3 * MIN).unwrap();
        assert_eq!(games.list[0].score, Some((3, 1)), "the watched player tells no side");
        games.see(&post(LIVE, ("me", "T"), (15, 9, 4), (4, 8)), 4 * MIN).unwrap();
        games.see(&post(OVER, ("mate", "T"), (0, 0, 0), (9, 13)), 5 * MIN).unwrap();
        assert!(!games.is_running());
        games.see(&post(OVER, ("mate", "T"), (0, 0, 0), (9, 13)), 6 * MIN).unwrap();
        let folder = games.folder().to_owned();
        let again = Games::open(folder.clone());
        let [found] = again.list.as_slice() else { panic!("{:?}", again.list) };
        assert_eq!((found.kills, found.deaths, found.assists), (15, 9, 4));
        assert_eq!((found.side, found.score), (Side::T, Some((13, 9))));
        assert_eq!(found.result(), Some(Ordering::Greater));
        assert_eq!((found.started, found.ended), (MIN, 5 * MIN), "the last screen adds nothing");
        assert_eq!(found.mode, "Competitive and Premier");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_new_match_on_the_same_map_is_told_from_a_way_back_into_one() {
        let mut games = games("again");
        let menu = Report::default();
        games.see(&post(LIVE, ("me", "CT"), (5, 3, 0), (4, 2)), MIN).unwrap();
        assert!(games.is_silent(3 * MIN, MIN) && !games.is_silent(2 * MIN, MIN));
        games.see(&menu, 2 * MIN).unwrap();
        assert!(!games.is_running() && !games.is_silent(9 * MIN, MIN));
        games.see(&post(LIVE, ("me", "CT"), (5, 4, 0), (4, 4)), 4 * MIN).unwrap();
        assert_eq!(games.list.len(), 1, "back after a disconnect");
        assert_eq!(games.list[0].result(), None, "not over yet");
        games.see(&post(LIVE, ("me", "T"), (0, 0, 0), (0, 0)), 6 * MIN).unwrap();
        assert_eq!(games.list.len(), 2, "its rounds start again");
        games.see(&post(OVER, ("me", "T"), (0, 5, 0), (13, 0)), 9 * MIN).unwrap();
        assert_eq!(games.list[1].result(), Some(Ordering::Less));
        games.see(&post(LIVE, ("me", "T"), (0, 5, 0), (13, 0)), 10 * MIN).unwrap();
        assert_eq!(games.list.len(), 3, "one that is over does not go on");
        fs::remove_dir_all(games.folder()).unwrap();
    }

    #[test]
    fn deathmatch_has_no_score_and_a_lost_kill_does_not_split_it() {
        let mut games = games("deathmatch");
        let live = ("deathmatch", "live");
        games.see(&post(live, ("me", "T"), (7, 2, 0), (90, 80)), MIN).unwrap();
        // A suicide takes a kill away.
        games.see(&post(live, ("me", "T"), (6, 3, 0), (90, 80)), 2 * MIN).unwrap();
        let over = post(("deathmatch", "gameover"), ("me", "T"), (30, 12, 0), (90, 80));
        games.see(&over, 9 * MIN).unwrap();
        let [found] = games.list.as_slice() else { panic!("{:?}", games.list) };
        assert_eq!((found.kills, found.score, found.result()), (30, None, None));
        fs::remove_dir_all(games.folder()).unwrap();
    }

    #[test]
    fn a_clip_belongs_to_the_match_it_was_saved_in() {
        let mut games = games("clip");
        games.see(&post(OVER, ("me", "CT"), (1, 0, 0), (13, 0)), 0).unwrap();
        assert!(games.list.is_empty(), "seen on its last screen only");
        games.see(&post(LIVE, ("me", "CT"), (1, 0, 0), (0, 0)), 10 * MIN).unwrap();
        games.see(&post(LIVE, ("me", "CT"), (2, 0, 0), (5, 0)), 20 * MIN).unwrap();
        let kills = |at| games.of_clip(at).map(|played| played.kills);
        assert_eq!(kills(9 * MIN), None);
        assert_eq!(kills(15 * MIN), Some(2));
        assert_eq!(kills(20 * MIN + 30_000), Some(2), "saved just after the end");
        assert_eq!(kills(22 * MIN), None);
        fs::remove_dir_all(games.folder()).unwrap();
    }
}
