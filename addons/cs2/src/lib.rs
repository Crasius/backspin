//! Counter-Strike 2: clips by match with map, score and result, and a match history, from what
//! the game posts to this PC by itself (Valve's Game State Integration).
//!
//! - **Whose numbers.** While the user is dead the game posts the player they watch: only a post
//!   about the user's own account changes their numbers and their side.
//! - **One match** goes on while the map and the mode stay and nothing in it counts backwards.
//!   Warm-up belongs to none, and a match is not opened on its last screen.
//! - **The result** is known only when the game says the match is over; one the user left keeps
//!   its last score.
//!
//! Everything the user sees is the library `kit-matches`. Based on Nolardz' work in GitHub pull
//! request 9.

pub mod sample;

use std::cell::Cell;
use std::cmp::Ordering;

use backspin::prelude::*;
use kit_matches::{Detail, Kda, Match, MatchGame, Matches, Outcome, Thing};
use serde::Deserialize;

#[derive(Default)]
pub struct Cs2 {
    /// The side the user played on last; at half time it changes.
    side: Cell<Option<Side>>,
}

impl Addon for Cs2 {
    fn setup(app: &mut Setup<Self>) {
        kit_matches::install(app);
        kit_game::install(app, &game_cs2::GAME).seen(|own, seen| own.said(seen.body, seen.at));
    }
}

const COMPETITIVE: Text = text!("mode.competitive");
const WINGMAN: Text = text!("mode.wingman");
const CASUAL: Text = text!("mode.casual");
const DEATHMATCH: Text = text!("mode.deathmatch");
const ARMS_RACE: Text = text!("mode.arms_race");
const RETAKES: Text = text!("mode.retakes");
const WORKSHOP: Text = text!("mode.workshop");

impl MatchGame for Cs2 {
    const GAME: &'static str = "cs2";
    const PAGE: Text = text!("page.title");
    const SEARCH: Text = text!("page.search");
    const EMPTY: Text = text!("page.empty");
    const WORDS: &'static [Text] =
        &[COMPETITIVE, WINGMAN, CASUAL, DEATHMATCH, ARMS_RACE, RETAKES, WORKSHOP];

    fn goes_on(last: &Match, seen: &Match, silent: Span) -> bool {
        let played = |of: &Match| of.rounds.map_or(0, |(won, lost)| won + lost);
        // Ten minutes are the way back after a lost connection (our own number).
        last.who == seen.who
            && last.mode == seen.mode
            && silent <= mins(10)
            && played(seen) >= played(last)
            && seen.kda.deaths >= last.kda.deaths
    }
}

impl Cs2 {
    /// One post of the game: its body, and when it came.
    pub fn said(&self, body: &[u8], at: Time) {
        let matches = Matches::<Self>::own();
        let post: Post = match serde_json::from_slice(body) {
            Ok(post) => post,
            Err(error) => return warn(format!("A post has another form than expected: {error}")),
        };
        let own = post.own();
        let map = post.map.filter(|map| map.phase != "warmup" && !map.name.is_empty());
        let Some(map) = map else {
            // The menu, or the warm-up before the next match.
            return matches.gone();
        };
        let last = matches.running().map(|(last, _)| last);
        let is_over = map.phase == "gameover";
        let Some(kda) = own.map(|(_, kda)| kda).or_else(|| Some(last.as_ref()?.kda)) else {
            return;
        };
        if is_over && last.is_none() {
            return;
        }
        if let Some((side, _)) = own {
            self.side.set(Some(side));
        }
        // Who is watched at half time does not tell the user's new side.
        let rounds = match own.is_none() && map.phase == "intermission" {
            true => last.as_ref().and_then(|last| last.rounds),
            false => self.side.get().and_then(|side| map.rounds(side)),
        };
        let mut seen = Match {
            who: Thing::new(format!("map-{}", map.name), called(&map.name)),
            mode: map.mode_name(),
            started: at,
            outcome: Outcome::Running,
            kda,
            rounds,
            ..Match::default()
        };
        if let Some(last) = last.filter(|last| Self::goes_on(last, &seen, at - last.ended)) {
            seen.length = at - last.started;
        }
        if let (true, Some((won, lost))) = (is_over, rounds) {
            seen.outcome = match won.cmp(&lost) {
                Ordering::Greater => Outcome::Won,
                Ordering::Less => Outcome::Lost,
                Ordering::Equal => Outcome::Draw,
            };
        }
        matches.now(seen, Detail::default());
        if is_over {
            // A mode without rounds ends without a winner.
            matches.gone();
        }
    }
}

/// A map as players call it: `de_dust2` as `Dust2`.
fn called(map: &str) -> String {
    let name = map.rsplit('/').next().unwrap_or(map);
    let kinds = ["de_", "cs_", "ar_"];
    let name = kinds.iter().find_map(|kind| name.strip_prefix(kind)).unwrap_or(name);
    let mut letters = name.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect::<String>().replace('_', " ")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
enum Side {
    #[serde(rename = "CT")]
    Ct,
    T,
    #[serde(other)]
    Other,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Post {
    provider: Account,
    map: Option<Map>,
    player: Option<Player>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Account {
    steamid: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Map {
    mode: String,
    name: String,
    phase: String,
    team_ct: Score,
    team_t: Score,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Score {
    score: u32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Player {
    steamid: String,
    team: Option<Side>,
    match_stats: Option<Stats>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct Stats {
    kills: i64,
    deaths: i64,
    assists: i64,
}

impl Post {
    /// The user's own side and numbers, when the post is about them.
    fn own(&self) -> Option<(Side, Kda)> {
        let is_user = |player: &&Player| {
            !player.steamid.is_empty() && player.steamid == self.provider.steamid
        };
        let player = self.player.as_ref().filter(is_user)?;
        let side = player.team.filter(|side| *side != Side::Other)?;
        let Stats { kills, deaths, assists } = player.match_stats?;
        // A team kill can bring the kills below nought.
        let count = |count: i64| u32::try_from(count).unwrap_or(0);
        Some((side, Kda::new(count(kills), count(deaths), count(assists))))
    }
}

impl Map {
    /// The rounds `side` won and lost; `None` in a mode that plays none.
    fn rounds(&self, side: Side) -> Option<(u32, u32)> {
        if matches!(self.mode.as_str(), "deathmatch" | "gungameprogressive") {
            return None;
        }
        let (ct, t) = (self.team_ct.score, self.team_t.score);
        Some(if side == Side::Ct { (ct, t) } else { (t, ct) })
    }

    /// A mode as players call it; one we do not know as the game does. Premier says that it is
    /// competitive.
    fn mode_name(&self) -> String {
        if self.name.to_ascii_lowercase().starts_with("workshop/") {
            return WORKSHOP.in_english().to_owned();
        }
        let name = match self.mode.as_str() {
            "competitive" => COMPETITIVE,
            "scrimcomp2v2" => WINGMAN,
            "casual" => CASUAL,
            "deathmatch" => DEATHMATCH,
            "gungameprogressive" => ARMS_RACE,
            "retakes" => RETAKES,
            "custom" => WORKSHOP,
            other => return other.to_owned(),
        };
        name.in_english().to_owned()
    }
}

backspin::export!(Cs2);
