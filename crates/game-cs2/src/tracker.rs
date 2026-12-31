//! Events from CS2 payloads (pure). CS2 reports state, not events, so the tracker compares each
//! payload with the last one in which the local player was `player` and emits what changed:
//!
//! - **Who.** Kills and deaths count only while `provider.steamid == player.steamid`: the local
//!   player plays. While they are dead (or watch a match), `player` is the player they watch, and
//!   that player's kills are not theirs. The tracker keeps the local player's last state across
//!   such stretches.
//! - **When.** Not in warm-up: only in the map phases `live`, `intermission` and `gameover` (the
//!   kill that ends a match arrives with `gameover`). Warm-up payloads still update the last
//!   state, so its kills never count later. A new match (another map, mode or account, or the
//!   menu, which sends no `map`) starts from scratch.
//! - **Which match** (`GsiTracker::current_match`): its mode (`Cs2Map::match_mode`) and its
//!   raw `map.mode` and `map.name`, for the user's per-mode choice and the recorder's log. The
//!   tracker emits its events in every mode; the engine decides whether they become clips.
//! - **Facets** (`GsiTracker::facet`) of that match, from its first payload, warm-up included,
//!   until the menu: the mode as a clip names it (`Cs2Mode::on_a_clip`; for a mode we do not know
//!   the raw `map.mode`, when the game sent one) and the map as the game names it (`de_mirage`,
//!   `workshop/<id>/<name>`): the code holds no readable map names, and none is guessed.
//! - **Weapons** in a match are logged once, at the first payload that carries the player's
//!   weapons (`... the player's weapons arrive in this match`): one-taps need them, so a
//!   match without that line tells a game that sends no weapons apart from a match without
//!   one-taps.
//! - **Kills** from rises of `player.state.round_kills`, headshots from the rise of
//!   `round_killhs` with it. One kill is one event: of the kind `headshot` when it
//!   was one, else `kill`; at most 10 per payload, a bound against malformed data: no mode has
//!   more enemies in one round. When `round_kills` falls a new round began; its kills count
//!   from zero. The first payload after a start or reconnect only sets the baseline: kills
//!   before it cannot be placed in time.
//! - **One-tap** (`one_tap`) for a headshot kill whose shot was a single bullet after a
//!   pause in firing, read from the magazine of the weapon in hand: at most one per payload,
//!   sent in place of that kill's headshot event, never beside it. The kind counts as a
//!   headshot and so as a kill (module `events`).
//! - **No multi-kill event.** The round's count is not sent: the trigger policy counts the
//!   kills of a round itself, and a clip's title counts its kill markers (module `events`).
//! - **Death** when `health` drops from above 0 to 0.
//! - **Round win** once per round when `round.phase` is `over` and `round.win_team` is the
//!   player's side, and **match win** once when `map.phase` turns `gameover` with the player's side
//!   ahead. The side comes from the player's last own payload, so a round won while the player is
//!   dead still counts, and a match the player only watches never does.
//! - **Clutch** (module `clutch`): the payloads do not say how many teammates are alive (the game
//!   sends `allplayers_*` only to observers), so the tracker asks for the numbers the picture
//!   shows ([`GsiTracker::wants_counts`]) while the player lives in a round that is played, and
//!   sends the clutch with the payload that decides the round.
//! - **The round's state** (played or decided, whoever won) is no event: the trigger policy reads
//!   it from each payload (`Cs2Payload::round_state`, `TriggerPolicy::on_round`) and keeps the
//!   kills of one round in one clip; a kill while the round is decided (`over`) joins that
//!   round's clip.
//!
//! Events carry the arrival time the caller passes. With our config (`buffer` 0, `throttle`
//! 0.1 s) the game sends a change within about 0.1 s, well inside every pre-roll.

use std::vec::Drain;

use bsp_integration::{GsiTracker, MatchInfo};
use bsp_model::clip::FacetKind;
use bsp_model::detect::Counts;
use bsp_model::event::{Event, EventDef, EventSource, RoundState};
use bsp_model::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::clutch::{Bomb, ClutchWatch};
use crate::events::{DEATH, HEADSHOT, KILL, MATCH_WIN, ONE_TAP, ROUND_WIN};
use crate::mode::Cs2Mode;
use crate::one_tap::OneTapWatch;
use crate::payload::{
    Cs2Map, Cs2Payload, Cs2Player, Cs2PlayerState, Cs2TeamScore, MapPhase, RoundPhase, Team,
};

/// A bound against malformed data; see the module doc.
const MAX_KILLS_PER_PAYLOAD: i64 = 10;

/// Turns a stream of CS2 payloads into events.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Cs2Tracker {
    /// The match the payloads belong to.
    game: Option<MatchState>,
    /// The player's numbers from their last own payload in this match.
    owner: Option<OwnerState>,
    /// The player's shots for one-taps; it starts over with `owner`.
    shots: OneTapWatch,
    #[serde(skip)]
    events: Vec<Event>,
    /// Lines for the recorder's log (`GsiTracker::take_notes`).
    #[serde(skip)]
    notes: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MatchState {
    account: String,
    map: String,
    mode_value: String,
    mode: Cs2Mode,
    /// The player's side from their last own payload; `None` while they have not played.
    side: Option<Team>,
    /// The line that the game sends the player's weapons was logged (module doc, Weapons).
    weapons_said: bool,
    /// A round win or loss was decided for the current `over` phase.
    round_settled: bool,
    /// The match result was decided for the current `gameover` phase.
    match_settled: bool,
    /// The phase of the round; `None` while no round counts (warm-up, half time).
    round: Option<RoundPhase>,
    /// What the round has shown of a clutch (module `clutch`); a new one with each round.
    clutch: ClutchWatch,
}

impl MatchState {
    /// Whether the round is played: neither freeze time nor decided.
    fn is_played(&self) -> bool {
        self.round == Some(RoundPhase::Live)
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct OwnerState {
    round_kills: Option<i64>,
    round_killhs: Option<i64>,
    health: Option<i64>,
}

impl OwnerState {
    /// This payload's numbers; a field the payload lacks keeps its last value.
    fn update(self, state: &Cs2PlayerState) -> Self {
        Self {
            round_kills: state.round_kills.or(self.round_kills),
            round_killhs: state.round_killhs.or(self.round_killhs),
            health: state.health.or(self.health),
        }
    }
}

impl GsiTracker for Cs2Tracker {
    type Payload = Cs2Payload;

    fn feed(&mut self, payload: &Cs2Payload, now: Timestamp) -> Drain<'_, Event> {
        self.events.clear();
        self.observe(payload, now);
        self.events.drain(..)
    }

    fn round_state(payload: &Cs2Payload) -> Option<RoundState> {
        payload.round_state()
    }

    /// The match of the last payload; `None` before a payload with a `map` and an account, and
    /// after the menu.
    fn current_match(&self) -> Option<MatchInfo<'_>> {
        let game = self.game.as_ref()?;
        Some(MatchInfo { mode: game.mode.def(), mode_value: &game.mode_value, map: &game.map })
    }

    /// The mode and the map of the match of the last payload (module doc, Facets).
    fn facet(&self, kind: FacetKind) -> Option<&str> {
        let game = self.game.as_ref()?;
        let stated = match kind {
            FacetKind::Mode => game.mode.on_a_clip().unwrap_or(&game.mode_value),
            FacetKind::Map => &game.map,
            FacetKind::Scenario => return None,
        };
        Some(stated).filter(|stated| !stated.trim().is_empty())
    }

    /// While the player lives in a round that is played (module doc, Clutch).
    fn wants_counts(&self) -> bool {
        let is_alive = self.owner.and_then(|own| own.health).is_some_and(|health| health > 0);
        let game = self.game.as_ref().filter(|game| game.is_played() && game.side.is_some());
        is_alive && game.is_some_and(|game| game.clutch.is_open())
    }

    fn seen(&mut self, counts: &Counts) -> Option<Event> {
        let game = self.game.as_mut()?;
        let clutch = game.clutch.seen(counts, game.side?)?;
        self.notes.push(format!("round won, {}", game.clutch.verdict(clutch.time)));
        Some(clutch)
    }

    fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }
}

impl Cs2Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn observe(&mut self, payload: &Cs2Payload, now: Timestamp) {
        let account = payload.provider.as_ref().and_then(|p| p.steamid.as_deref());
        let (Some(account), Some(map)) = (account, payload.map.as_ref()) else {
            self.game = None;
            self.owner = None;
            self.shots = OneTapWatch::default();
            return;
        };
        let map_name = map.name.as_deref().unwrap_or_default();
        let mode_value = map.mode.as_deref().unwrap_or_default();
        let same = self.game.as_ref().is_some_and(|g| {
            g.account == account && g.map == map_name && g.mode_value == mode_value
        });
        if !same {
            self.game = Some(MatchState {
                account: account.to_owned(),
                map: map_name.to_owned(),
                mode_value: mode_value.to_owned(),
                mode: map.match_mode(),
                side: None,
                weapons_said: false,
                round_settled: false,
                match_settled: false,
                round: None,
                clutch: ClutchWatch::default(),
            });
            self.owner = None;
            self.shots = OneTapWatch::default();
        }
        let counts =
            matches!(map.phase, Some(MapPhase::Live | MapPhase::Intermission | MapPhase::Gameover));
        let own = payload.player.as_ref().filter(|p| p.steamid.as_deref() == Some(account));
        self.say_weapons(payload.player.as_ref());
        if let Some(player) = own {
            if let (Some(game), Some(side @ (Team::CounterTerrorists | Team::Terrorists))) =
                (self.game.as_mut(), player.team)
            {
                game.side = Some(side);
            }
            // Before the kills: a shot of this payload counts before its kill (`one_tap`).
            self.shots.observe(player, now);
            if let Some(state) = &player.state {
                let previous = self.owner;
                let current = previous.unwrap_or_default().update(state);
                if let Some(previous) = previous.filter(|_| counts) {
                    self.kills_and_death(previous, current, now);
                }
                self.owner = Some(current);
            }
        }
        let phase = payload.round.as_ref().and_then(|round| round.phase);
        if let Some(game) = self.game.as_mut() {
            game.round = phase.filter(|_| counts);
            if phase == Some(RoundPhase::Freezetime) {
                game.clutch = ClutchWatch::default();
            }
        }
        self.outcomes(payload, map, counts, now);
        // After the outcome: who falls with the round's last shot lived in it.
        let health = own.and(self.owner).and_then(|own| own.health);
        if let Some(game) = self.game.as_mut().filter(|game| game.is_played())
            && payload.player.is_some()
            && health.is_none_or(|health| health <= 0)
        {
            game.clutch.out(now);
        }
    }

    /// Logs once per match that the game sends the player's weapons (module doc, Weapons).
    fn say_weapons(&mut self, player: Option<&Cs2Player>) {
        let armed = player.and_then(|p| p.weapons.as_ref()).is_some_and(|w| !w.is_empty());
        if let Some(game) = self.game.as_mut().filter(|game| armed && !game.weapons_said) {
            game.weapons_said = true;
            self.notes.push("the player's weapons arrive in this match".to_owned());
        }
    }

    fn kills_and_death(&mut self, previous: OwnerState, current: OwnerState, now: Timestamp) {
        if let (Some(before), Some(after)) = (previous.round_kills, current.round_kills) {
            let hs_before = previous.round_killhs.unwrap_or(0);
            let hs_after = current.round_killhs.unwrap_or(0);
            // A fall means a new round: its kills count from zero.
            let (kills, headshots) = if after >= before {
                (after - before, hs_after - hs_before)
            } else {
                (after, hs_after)
            };
            let kills = kills.clamp(0, MAX_KILLS_PER_PAYLOAD);
            let headshots = headshots.clamp(0, kills);
            // The one-tap takes the place of one headshot of the payload (module doc).
            let one_taps = i64::from(headshots > 0 && self.shots.take_kill(now));
            for index in 0..kills {
                let kind = match index {
                    i if i < one_taps => &ONE_TAP,
                    i if i < headshots => &HEADSHOT,
                    _ => &KILL,
                };
                self.push(kind, now);
            }
            if let Some(game) = self.game.as_mut() {
                (0..kills).for_each(|_| game.clutch.kill(now));
            }
        }
        let died = previous.health.is_some_and(|h| h > 0) && current.health.is_some_and(|h| h <= 0);
        if died {
            self.push(&DEATH, now);
        }
    }

    fn outcomes(&mut self, payload: &Cs2Payload, map: &Cs2Map, counts: bool, now: Timestamp) {
        let Some(game) = self.game.as_mut() else { return };
        let round = payload.round.as_ref();
        let over = round.and_then(|r| r.phase) == Some(RoundPhase::Over);
        let winner = round.and_then(|r| r.win_team);
        let gameover = map.phase == Some(MapPhase::Gameover);
        let bomb = match round.and_then(|r| r.bomb.as_deref()) {
            Some("defused") => Bomb::Defused,
            Some("exploded") => Bomb::Exploded,
            _ => Bomb::Neither,
        };
        let mut won: Vec<&'static EventDef> = Vec::new();
        let mut clutch = None;
        if let Some(side) = game.side.filter(|_| counts) {
            if over && !game.round_settled && winner.is_some() {
                game.round_settled = true;
                if winner == Some(side) {
                    won.push(&ROUND_WIN);
                    clutch = game.clutch.won(now, bomb);
                }
                let how = if winner == Some(side) { "won" } else { "lost" };
                self.notes.push(format!("round {how}, {}", game.clutch.verdict(now)));
            }
            if gameover && !game.match_settled {
                game.match_settled = true;
                if side_ahead(map, side) {
                    won.push(&MATCH_WIN);
                }
            }
        }
        if !over {
            game.round_settled = false;
        }
        if !gameover {
            game.match_settled = false;
        }
        for kind in won {
            self.push(kind, now);
        }
        self.events.extend(clutch);
    }

    fn push(&mut self, kind: &'static EventDef, now: Timestamp) {
        self.events.push(Event::new(kind, now, EventSource::GameApi));
    }
}

/// Whether `side` has more rounds than the other side.
fn side_ahead(map: &Cs2Map, side: Team) -> bool {
    let score = |team: Option<&Cs2TeamScore>| team.and_then(|t| t.score).unwrap_or(0);
    let (ct, t) = (score(map.team_ct.as_ref()), score(map.team_t.as_ref()));
    match side {
        Team::CounterTerrorists => ct > t,
        Team::Terrorists => t > ct,
        Team::Other => false,
    }
}
