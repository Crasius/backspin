//! Riot's match details read into the player's [`MatchReport`] (module `riot`; the shape is the
//! community's `MatchDetailsResponse` \[docs, community: valapidocs.techchrism.me, "GET Match
//! Details"\]; not checked against a real answer). Pure: bytes and the player's
//! id in, the report out.
//!
//! - **Only the player's moments leave** (`bsp_integration::report`, module doc). Every player's
//!   kills are read to find the round's first kill, its last and who of the player's team died,
//!   and one time per round for the anchors; no other player's id, name or moment is kept.
//! - **Times.** A kill's `gameTime` is milliseconds since the match's start, the report's zero; its
//!   `roundTime` since its round's start. A round starts at `gameTime - roundTime` of its kills
//!   (the earliest such value), and the spike's `plantRoundTime` and `defuseRoundTime` count from
//!   it too. A round without a kill has no start, so its plant and defuse have no time of their
//!   own and stand at the round's end the log timed.
//! - **Events:** each of the player's kills (a `knife_kill` when the finishing damage is `Melee`,
//!   a `first_blood` when it is the round's first kill, else a `kill`), deaths and assists
//!   (`assistants`), the spike planted (`bombPlanter`) and defused (`bombDefuser`) by the player,
//!   the round ceremonies (module `crate::events`, Ceremonies) and the match won by the player's
//!   team (`teams[].won`), at the match's end.
//! - **Anchors:** the end of a round won by elimination is its last kill; of one won by a
//!   defuse, the defuse; of one won by the spike, the plant and [`SPIKE_TIMER`]. A round that
//!   ran out of time or was surrendered has none. The match's end is its `gameLengthMillis`.
//! - **Rounds** are numbered from 0 as the log numbers them (`roundNum`, a kill's `round`);
//!   not tested, since the log's numbering is seen in one Deathmatch only.
//! - **Facets:** the queue as the match's mode ([`QUEUES`]): Competitive, Unrated and Premier
//!   share one game mode in the log, the report tells them apart. A queue we do not know adds
//!   none, and the log's mode stands.
//! - **Bounds** (our own): at most [`MAX_ROUNDS`] rounds and [`MAX_KILLS`] kills are read, every
//!   time lies within 0 to [`MAX_TIME`] or is dropped, every round number within 0 to
//!   [`MAX_ROUNDS`]; arithmetic saturates. A shape that does not read fails the attempt, a missing
//!   player too ("Riot's match data does not name you").
#![warn(clippy::indexing_slicing)]

use bsp_integration::{MatchMoment, MatchReport, ReportAnchor, ReportError, ReportEvent};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::EventDef;
use bsp_model::time::{TimeSpan, WallTime};
use serde::{Deserialize, Deserializer};

use crate::events::{
    ASSIST, CLUTCH, DEATH, FIRST_BLOOD, FLAWLESS, KILL, KNIFE_KILL, MATCH_WIN, SPIKE_DEFUSE,
    SPIKE_PLANT, TEAM_ACE, THRIFTY,
};

/// The most rounds read (module doc, Bounds).
pub const MAX_ROUNDS: usize = 64;
/// The most kills read.
pub const MAX_KILLS: usize = 2048;
/// The latest time a report's moment may have: 6 hours in milliseconds.
pub const MAX_TIME: i64 = 6 * 3600 * 1000;
/// The spike's fuse from its plant to its detonation: 45 s \[docs, community; not tested here\].
pub const SPIKE_TIMER: i64 = 45_000;
/// The earliest wall time a match's start may have, 2020-01-01 (VALORANT came out in 2020).
const EARLIEST_START: i64 = 1_577_836_800_000;

/// The queues and the words the match's mode facet gets for them (module doc, Facets):
/// Riot's `queueID` values \[docs, community: the queue ids of valorant-api.com's game modes;
/// not tested beyond the docs\].
pub const QUEUES: &[(&str, &str)] = &[
    ("competitive", "Competitive"),
    ("unrated", "Unrated"),
    ("premier", "Premier"),
    ("swiftplay", "Swiftplay"),
    ("spikerush", "Spike Rush"),
    ("deathmatch", "Deathmatch"),
    ("hurm", "Team Deathmatch"),
    ("ggteam", "Escalation"),
    ("onefa", "Replication"),
    ("snowball", "Snowball Fight"),
];

const UNREAD: &str = "Riot's match data did not read";

/// The player's report of the match details `body`; `owner` is the player's id (module
/// doc).
pub fn read_match(body: &[u8], owner: &str) -> Result<MatchReport, ReportError> {
    let details: Details =
        serde_json::from_slice(body).map_err(|_| ReportError::Failed(UNREAD.to_owned()))?;
    let me = details
        .players
        .iter()
        .find(|player| player.subject == owner)
        .ok_or_else(|| ReportError::Failed("Riot's match data does not name you".to_owned()))?;
    let read = Reader { details: &details, owner, team: &me.team_id };
    Ok(read.report())
}

/// A null where a list, a text or a flag stands reads as its default.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// The parts of the answer the report reads (module doc).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Details {
    match_info: Info,
    #[serde(default, deserialize_with = "or_default")]
    players: Vec<Player>,
    #[serde(default, deserialize_with = "or_default")]
    teams: Vec<Team>,
    #[serde(default, deserialize_with = "or_default")]
    round_results: Vec<Outcome>,
    #[serde(default, deserialize_with = "or_default")]
    kills: Vec<Kill>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    #[serde(rename = "queueID", default, deserialize_with = "or_default")]
    queue_id: String,
    #[serde(rename = "provisioningFlowID", default, deserialize_with = "or_default")]
    provisioning: String,
    #[serde(default)]
    game_length_millis: Option<i64>,
    #[serde(default)]
    game_start_millis: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Player {
    #[serde(default, deserialize_with = "or_default")]
    subject: String,
    #[serde(default, deserialize_with = "or_default")]
    team_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Team {
    #[serde(default, deserialize_with = "or_default")]
    team_id: String,
    #[serde(default, deserialize_with = "or_default")]
    won: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    #[serde(default)]
    round_num: Option<i64>,
    #[serde(default, deserialize_with = "or_default")]
    round_result_code: String,
    #[serde(default, deserialize_with = "or_default")]
    round_ceremony: String,
    #[serde(default, deserialize_with = "or_default")]
    winning_team: String,
    #[serde(default, deserialize_with = "or_default")]
    bomb_planter: String,
    #[serde(default, deserialize_with = "or_default")]
    bomb_defuser: String,
    #[serde(default)]
    plant_round_time: Option<i64>,
    #[serde(default)]
    defuse_round_time: Option<i64>,
    #[serde(default, deserialize_with = "or_default")]
    player_stats: Vec<RoundPlayer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoundPlayer {
    #[serde(default, deserialize_with = "or_default")]
    kills: Vec<Kill>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Kill {
    #[serde(default)]
    game_time: Option<i64>,
    #[serde(default)]
    round_time: Option<i64>,
    #[serde(default, deserialize_with = "or_default")]
    killer: String,
    #[serde(default, deserialize_with = "or_default")]
    victim: String,
    #[serde(default, deserialize_with = "or_default")]
    assistants: Vec<String>,
    #[serde(default, deserialize_with = "or_default")]
    finishing_damage: Damage,
    /// Only on the match's list of kills; a round's lists give the round by their place.
    #[serde(default)]
    round: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Damage {
    #[serde(default, deserialize_with = "or_default")]
    damage_type: String,
}

/// A time of the report, when it lies within its bounds (module doc, Bounds).
fn time(millis: Option<i64>) -> Option<i64> {
    millis.filter(|millis| (0..=MAX_TIME).contains(millis))
}

/// A round's number, when it lies within its bounds.
fn round_number(number: Option<i64>) -> Option<u32> {
    let number = u32::try_from(number?).ok()?;
    (usize::try_from(number).ok()? < MAX_ROUNDS).then_some(number)
}

/// One kill with its round, its times checked.
#[derive(Clone, Copy)]
struct Timed<'a> {
    round: u32,
    at: i64,
    /// Since its round's start, when the report states it.
    in_round: Option<i64>,
    kill: &'a Kill,
}

/// What the parse reads the player's moments with (module doc).
struct Reader<'a> {
    details: &'a Details,
    owner: &'a str,
    team: &'a str,
}

impl Reader<'_> {
    fn report(&self) -> MatchReport {
        let kills = self.kills();
        let rounds: Vec<(u32, &Outcome)> = self
            .details
            .round_results
            .iter()
            .take(MAX_ROUNDS)
            .filter_map(|round| Some((round_number(round.round_num)?, round)))
            .collect();
        let mut events = Vec::new();
        let mut anchors = Vec::new();
        self.kill_events(&kills, &mut events);
        for &(number, round) in &rounds {
            let of_round: Vec<Timed<'_>> =
                kills.iter().copied().filter(|kill| kill.round == number).collect();
            let start = of_round
                .iter()
                .filter_map(|kill| Some(kill.at.saturating_sub(kill.in_round?)))
                .min();
            let end = round_end(round, &of_round, start);
            if let Some(end) = end {
                anchors.push(ReportAnchor { moment: MatchMoment::RoundEnd(number), at: span(end) });
            }
            self.round_events(number, round, (&of_round, start, end), &mut events);
        }
        let length = time(self.details.match_info.game_length_millis);
        if let Some(length) = length {
            anchors.push(ReportAnchor { moment: MatchMoment::MatchEnd, at: span(length) });
        }
        let won = self.details.teams.iter().any(|team| team.team_id == self.team && team.won);
        if won {
            events.push(event(&MATCH_WIN, length, None));
        }
        let zero_wall = self
            .details
            .match_info
            .game_start_millis
            .filter(|start| *start >= EARLIEST_START)
            .map(WallTime::from_unix_millis);
        MatchReport { events, anchors, zero_wall, facets: self.facets() }
    }

    /// Every kill of the match with its round, in time order: the match's list, else the rounds'
    /// lists (module doc, Bounds).
    fn kills(&self) -> Vec<Timed<'_>> {
        let listed = self.details.kills.iter().take(MAX_KILLS).filter_map(|kill| {
            Some(Timed {
                round: round_number(kill.round)?,
                at: time(kill.game_time)?,
                in_round: time(kill.round_time),
                kill,
            })
        });
        let mut kills: Vec<Timed<'_>> = listed.collect();
        if kills.is_empty() {
            let rounds = self.details.round_results.iter().take(MAX_ROUNDS);
            let of_rounds =
                rounds.filter_map(|round| Some((round_number(round.round_num)?, round)));
            let all = of_rounds.flat_map(|(number, round)| {
                round
                    .player_stats
                    .iter()
                    .flat_map(move |stats| stats.kills.iter().map(move |kill| (number, kill)))
            });
            kills = all
                .take(MAX_KILLS)
                .filter_map(|(round, kill)| {
                    Some(Timed {
                        round,
                        at: time(kill.game_time)?,
                        in_round: time(kill.round_time),
                        kill,
                    })
                })
                .collect();
        }
        kills.sort_by_key(|kill| (kill.round, kill.at));
        kills
    }

    /// The player's kills, deaths and assists (module doc, Events).
    fn kill_events(&self, kills: &[Timed<'_>], events: &mut Vec<ReportEvent>) {
        let mut first_of_round = None;
        for timed in kills {
            let first = first_of_round != Some(timed.round);
            first_of_round = Some(timed.round);
            let kill = timed.kill;
            let (at, round) = (Some(timed.at), Some(timed.round));
            if kill.killer == self.owner && kill.victim != self.owner {
                let kind = if kill.finishing_damage.damage_type == "Melee" {
                    &KNIFE_KILL
                } else if first {
                    &FIRST_BLOOD
                } else {
                    &KILL
                };
                events.push(event(kind, at, round));
            }
            if kill.victim == self.owner {
                events.push(event(&DEATH, at, round));
            }
            if kill.killer != self.owner && kill.assistants.iter().any(|who| who == self.owner) {
                events.push(event(&ASSIST, at, round));
            }
        }
    }

    /// The spike and the ceremony of round `number` (module doc, Events), `start` and `end` the
    /// round's times when the report states them.
    fn round_events(
        &self,
        number: u32,
        round: &Outcome,
        (kills, start, end): (&[Timed<'_>], Option<i64>, Option<i64>),
        events: &mut Vec<ReportEvent>,
    ) {
        let since_start = |millis: Option<i64>| {
            let millis = millis.filter(|millis| *millis > 0)?;
            time(Some(start?.saturating_add(millis)))
        };
        let round_of = Some(number);
        if round.bomb_planter == self.owner && round.plant_round_time.is_some_and(|t| t > 0) {
            events.push(event(&SPIKE_PLANT, since_start(round.plant_round_time), round_of));
        }
        if round.bomb_defuser == self.owner && round.defuse_round_time.is_some_and(|t| t > 0) {
            events.push(event(&SPIKE_DEFUSE, since_start(round.defuse_round_time), round_of));
        }
        if round.winning_team != self.team || self.team.is_empty() {
            return;
        }
        let kind = match round.round_ceremony.as_str() {
            "CeremonyClutch" if self.clutched(kills) => Some(&CLUTCH),
            "CeremonyFlawless" => Some(&FLAWLESS),
            "CeremonyThrifty" => Some(&THRIFTY),
            "CeremonyTeamAce" => Some(&TEAM_ACE),
            _ => None,
        };
        if let Some(kind) = kind {
            events.push(event(kind, end, round_of));
        }
    }

    /// Whether the player won a round with `kills` as the last one standing of the team: the
    /// player lived and every teammate died (module `crate::events`, Ceremonies).
    fn clutched(&self, kills: &[Timed<'_>]) -> bool {
        let died = |who: &str| kills.iter().any(|kill| kill.kill.victim == who);
        let mut mates = self
            .details
            .players
            .iter()
            .filter(|player| player.team_id == self.team && player.subject != self.owner)
            .peekable();
        mates.peek().is_some() && !died(self.owner) && mates.all(|mate| died(&mate.subject))
    }

    /// The match's facets (module doc, Facets).
    fn facets(&self) -> Vec<Facet> {
        let info = &self.details.match_info;
        let queue = QUEUES.iter().find(|(id, _)| *id == info.queue_id).map(|(_, words)| *words);
        let custom = (info.provisioning == "CustomGame").then_some("Custom");
        custom
            .or(queue)
            .map(|value| Facet { kind: FacetKind::Mode, value: value.to_owned() })
            .into_iter()
            .collect()
    }
}

/// The end of `round` with `kills` that started at `start` (module doc, Anchors).
fn round_end(round: &Outcome, kills: &[Timed<'_>], start: Option<i64>) -> Option<i64> {
    let after_start = |millis: Option<i64>| {
        let millis = millis.filter(|millis| *millis > 0)?;
        time(Some(start?.saturating_add(millis)))
    };
    match round.round_result_code.as_str() {
        "Elimination" => kills.iter().map(|kill| kill.at).max(),
        "Defuse" => after_start(round.defuse_round_time),
        "Detonate" => after_start(round.plant_round_time.map(|t| t.saturating_add(SPIKE_TIMER))),
        _ => None,
    }
}

fn span(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
}

fn event(kind: &'static EventDef, at: Option<i64>, round: Option<u32>) -> ReportEvent {
    ReportEvent { kind, at: at.map(span), round, value: 0 }
}
