//! Events from Dota 2 payloads (pure). Like CS2, Dota 2 reports state, not events: the player's
//! match totals of kills, deaths and assists, and the winner once the match is decided. The
//! tracker compares each payload with the player's last one and emits what changed:
//!
//! - **Who.** The payload's `player.steamid` is the player: Dota 2 sends the local player's numbers
//!   while they play, dead or alive, and a spectator's payload has no top-level numbers
//!   (`payload`, module doc), so it reports nothing.
//! - **One match.** A new `map.matchid` or another account starts from scratch, and so does a
//!   payload without `map` (the dashboard between matches). The first payload of a match, or the
//!   first after a start or a reconnect, only sets the baseline: kills before it cannot be placed
//!   in time.
//! - **Kills, assists, deaths** from rises of `player.kills`, `assists` and `deaths`, one event
//!   each, at most 10 of each kind per payload (a bound against malformed data: a payload follows
//!   every change within 0.1 s, our config's throttle). A total that falls is a new baseline. Dota
//!   2 has no headshots; every kill is the game's `kill` (module `events`).
//! - **No multi-kill event.** One kill is one event: the trigger policy counts the
//!   kills of a fight itself, and a clip's title counts its kill markers, so the tracker keeps
//!   no run of kills and no window of its own.
//! - **Match win** once per match when `map.win_team` turns to the player's side
//!   (`player.team_name` of their own payloads in this match). A winner the match's first payload
//!   already names (the recorder started after the end) is baseline, and a match the player only
//!   watches never counts.
//! - **Not derived:** rounds (Dota 2 has none) and clutches; Roshan, towers, couriers and runes
//!   are not asked for in the config.
//!
//! Events carry the arrival time the caller passes, like CS2's.

use std::vec::Drain;

use bsp_integration::GsiTracker;
use bsp_model::event::{Event, EventDef, EventSource};
use bsp_model::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::events::{ASSIST, DEATH, KILL, MATCH_WIN};
use crate::payload::{Dota2Payload, Dota2Player, MatchId, Side};

/// A bound against malformed data; see the module doc.
const MAX_PER_PAYLOAD: i64 = 10;

/// Turns a stream of Dota 2 payloads into events.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Dota2Tracker {
    /// The match the payloads belong to.
    game: Option<MatchState>,
    /// The player's totals from their last own payload in this match.
    owner: Option<Totals>,
    #[serde(skip)]
    events: Vec<Event>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MatchState {
    account: String,
    id: Option<MatchId>,
    /// The player's side from their own payloads.
    side: Option<Side>,
    /// The match win was decided.
    settled: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Totals {
    kills: Option<i64>,
    deaths: Option<i64>,
    assists: Option<i64>,
}

impl Totals {
    /// This payload's totals; a field the payload lacks keeps its last value.
    fn update(self, player: &Dota2Player) -> Self {
        Self {
            kills: player.kills.or(self.kills),
            deaths: player.deaths.or(self.deaths),
            assists: player.assists.or(self.assists),
        }
    }
}

impl GsiTracker for Dota2Tracker {
    type Payload = Dota2Payload;

    fn feed(&mut self, payload: &Dota2Payload, now: Timestamp) -> Drain<'_, Event> {
        self.events.clear();
        self.observe(payload, now);
        self.events.drain(..)
    }
}

impl Dota2Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn observe(&mut self, payload: &Dota2Payload, now: Timestamp) {
        let Some(map) = payload.map.as_ref() else {
            self.reset();
            return;
        };
        let player = payload.player.as_ref();
        let Some((player, account)) = player.and_then(|p| p.steamid.as_deref().map(|id| (p, id)))
        else {
            // A spectator's payload or one without the player: nothing of the player's.
            return;
        };
        let same = self
            .game
            .as_ref()
            .is_some_and(|game| game.account == account && game.id == map.matchid);
        if !same {
            self.reset();
            self.game = Some(MatchState {
                account: account.to_owned(),
                id: map.matchid.clone(),
                side: None,
                // A winner already named on the first payload is part of the baseline.
                settled: decided(map.win_team).is_some(),
            });
        }
        if let Some(game) = self.game.as_mut()
            && let Some(side @ (Side::Radiant | Side::Dire)) = player.team_name
        {
            game.side = Some(side);
        }
        let previous = self.owner;
        let current = previous.unwrap_or_default().update(player);
        if let Some(previous) = previous {
            self.changes(previous, current, now);
        }
        self.owner = Some(current);
        self.outcome(map.win_team, now);
    }

    fn changes(&mut self, previous: Totals, current: Totals, now: Timestamp) {
        for _ in 0..rise(previous.kills, current.kills) {
            self.push(&KILL, now);
        }
        for _ in 0..rise(previous.assists, current.assists) {
            self.push(&ASSIST, now);
        }
        for _ in 0..rise(previous.deaths, current.deaths) {
            self.push(&DEATH, now);
        }
    }

    fn outcome(&mut self, winner: Option<Side>, now: Timestamp) {
        let Some(game) = self.game.as_mut() else { return };
        let (Some(winner), Some(side)) = (decided(winner), game.side) else { return };
        if game.settled {
            return;
        }
        game.settled = true;
        if winner == side {
            self.push(&MATCH_WIN, now);
        }
    }

    fn reset(&mut self) {
        self.game = None;
        self.owner = None;
    }

    fn push(&mut self, kind: &'static EventDef, now: Timestamp) {
        self.events.push(Event::new(kind, now, EventSource::GameApi));
    }
}

/// The winning side, once the match is decided.
fn decided(winner: Option<Side>) -> Option<Side> {
    winner.filter(|side| matches!(side, Side::Radiant | Side::Dire))
}

/// How far a total rose, bounded (module doc); 0 when either is unknown or it fell.
fn rise(before: Option<i64>, after: Option<i64>) -> i64 {
    match (before, after) {
        (Some(before), Some(after)) => after.saturating_sub(before).clamp(0, MAX_PER_PAYLOAD),
        _ => 0,
    }
}
