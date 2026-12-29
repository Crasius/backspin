//! Events from League of Legends snapshots (pure). Unlike the GSI games, League reports events,
//! each with an id and its game time, every second the whole list of the match so far; the
//! tracker turns the player's new ones into `Event`s:
//!
//! - **Who.** The snapshot's active player is the one recorded. A name in an event is theirs when
//!   it is their whole Riot ID or its game name, the part before the last `#` (module `payload`,
//!   Names of players). Another player who shares the game name under another tag would count
//!   too; a match rarely has one. An empty active player reports nothing.
//! - **New events** by `EventID`: an id seen in this match never counts twice. The first snapshot
//!   of a match, the first after the API went silent ([`LeagueTracker::reset`]), one of another
//!   active player, and one whose newest id is lower than the newest seen (a new match) only set
//!   the baseline: events from before it cannot be placed in the replay buffer.
//! - **Kinds** (module `events`). `ChampionKill` with the player as `KillerName` is a `kill`
//!   (League has no headshots), as `VictimName` a `death`, among `Assisters` an `assist`.
//!   `GameEnd` with `Result` `Win` is the `match_win`. The game's `Multikill` is no event of
//!   ours: one kill is one event, and the trigger policy counts a fight's kills
//!   itself. Turrets, dragons, barons, `FirstBlood` and `Ace` are no kind of ours either.
//! - **Time.** An event happened `gameTime - EventTime` before the snapshot arrived, so its time
//!   is the arrival minus that span, clamped to the arrival: the event list is read just before
//!   the game time, so a fresh event's `EventTime` may pass `gameTime`.
//! - **Bound.** At most 32 events per snapshot (our own bound against malformed data; a snapshot
//!   comes every second).
//! - **Facets** (`PollTracker::facet`): the match's mode is the game stats' `gameMode` as the API
//!   names it (`CLASSIC`, `ARAM`), from the last snapshot until the API goes silent. The round
//!   reads it with the game time, so it costs no request. The API's names are not the client's
//!   words (Summoner's Rift is `CLASSIC`); without a checked response, no table of readable names
//!   is guessed. The champion and the map are not read: the champion needs a request the round does
//!   not make (`/liveclientdata/playerlist`), and the map follows the mode.

use std::collections::BTreeSet;
use std::vec::Drain;

use bsp_model::clip::FacetKind;
use bsp_model::event::{Event, EventDef, EventSource};
use bsp_model::time::{TimeSpan, Timestamp};

use bsp_integration::PollTracker;
use serde::{Deserialize, Serialize};

use crate::events::{ASSIST, DEATH, KILL, MATCH_WIN};
use crate::payload::{LeagueEvent, LeagueEventName, LeagueSnapshot};

/// A bound against malformed data; see the module doc.
pub const MAX_PER_SNAPSHOT: usize = 32;

/// Turns a stream of League of Legends snapshots into events.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct LeagueTracker {
    /// The match since the baseline.
    game: Option<MatchState>,
    #[serde(skip)]
    events: Vec<Event>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MatchState {
    owner: String,
    seen: BTreeSet<i64>,
    newest: Option<i64>,
    /// `gameMode` of the last snapshot (module doc, Facets).
    mode: Option<String>,
}

impl PollTracker for LeagueTracker {
    type Snapshot = LeagueSnapshot;

    fn feed(&mut self, snapshot: &LeagueSnapshot, at: Timestamp) -> Drain<'_, Event> {
        self.events.clear();
        self.observe(snapshot, at);
        self.events.drain(..)
    }

    /// The API went silent: the next snapshot is a new baseline (module doc, New events).
    fn reset(&mut self) {
        self.game = None;
    }

    /// The mode of the match of the last snapshot (module doc, Facets).
    fn facet(&self, kind: FacetKind) -> Option<&str> {
        let mode = self.game.as_ref()?.mode.as_deref()?;
        (kind == FacetKind::Mode && !mode.trim().is_empty()).then_some(mode)
    }
}

impl LeagueTracker {
    pub fn new() -> Self {
        Self::default()
    }

    fn observe(&mut self, snapshot: &LeagueSnapshot, at: Timestamp) {
        let newest = snapshot.events.iter().map(|event| event.id).max();
        let Self { game, events } = self;
        let state = match game {
            Some(state) if state.owner == snapshot.active_player && newest >= state.newest => state,
            _ => {
                let seen = snapshot.events.iter().map(|event| event.id).collect();
                let (owner, mode) = (snapshot.active_player.clone(), snapshot.game_mode.clone());
                *game = Some(MatchState { owner, seen, newest, mode });
                return;
            }
        };
        state.newest = newest;
        if state.mode != snapshot.game_mode {
            state.mode.clone_from(&snapshot.game_mode);
        }
        let owner = Owner::new(&state.owner);
        for event in &snapshot.events {
            if !state.seen.insert(event.id) || events.len() >= MAX_PER_SNAPSHOT {
                continue;
            }
            if let Some(kind) = owner.kind(event) {
                let time = placed(at, snapshot.game_time, event.time);
                events.push(Event::new(kind, time, EventSource::GameApi));
            }
        }
    }
}

/// The player's names (module doc, Who).
struct Owner<'a> {
    riot_id: &'a str,
    game_name: &'a str,
}

impl<'a> Owner<'a> {
    fn new(riot_id: &'a str) -> Self {
        let game_name = riot_id.rsplit_once('#').map_or(riot_id, |(name, _)| name);
        Self { riot_id, game_name }
    }

    fn is(&self, name: Option<&str>) -> bool {
        name.is_some_and(|name| {
            !name.is_empty() && (name == self.riot_id || name == self.game_name)
        })
    }

    /// The player's event kind of `event`, if it has one (module doc, Kinds).
    fn kind(&self, event: &LeagueEvent) -> Option<&'static EventDef> {
        match event.name {
            LeagueEventName::ChampionKill if self.is(event.killer.as_deref()) => Some(&KILL),
            LeagueEventName::ChampionKill if self.is(event.victim.as_deref()) => Some(&DEATH),
            LeagueEventName::ChampionKill
                if event.assisters.iter().any(|name| self.is(Some(name))) =>
            {
                Some(&ASSIST)
            }
            LeagueEventName::GameEnd if event.result.as_deref() == Some("Win") => Some(&MATCH_WIN),
            _ => None,
        }
    }
}

/// The time of an event at `event_time` on the match clock, which read `game_time` at `at`
/// (module doc, Time).
fn placed(at: Timestamp, game_time: f64, event_time: f64) -> Timestamp {
    at - TimeSpan::from_secs_f64(game_time - event_time).max(TimeSpan::ZERO)
}
