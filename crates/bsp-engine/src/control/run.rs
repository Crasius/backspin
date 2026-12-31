//! A run: everything the control thread holds for one running game, apart from what the engine
//! has once.
//!
//! - **What a run holds.** The watcher's sighting of its game and when that process was first
//!   seen, the session of the game ([`Session`]), the settings it runs on, its trigger policy and
//!   recent events, the facts its sources state of its match ([`facts`]: the mode gate, the
//!   rounds), what it keeps for its game's match report (`super::report`), and its replay
//!   buffer ([`Live`]): its stages run while it holds the capture.
//! - **When.** A run begins with the first sighting of its game and ends with the scan that finds
//!   no window of it, per game (`super::ticks`, Watcher); at most [`front::MAX_RUNS`] at once.
//!   Which run holds the capture is the rule of [`front`]; only the holder's pipeline runs.
//!   A run that loses the capture parks its buffer (`super::effects`, Holder): its ring stays,
//!   unwritten, until it holds the capture again or has been parked for its buffer length; its
//!   session, policy and events stay, so its sources' events still reach it and its clips are cut
//!   from the parked ring.
//! - **What stays on `Control`.** The engine's singletons: the stage counters, the health, the
//!   active device, the poll threads, the stats watches, the push listener, the running and
//!   finishing recordings (the holder's), the facets and the daily budget (both keyed by game),
//!   and the settings as the recorder sent them, from which each run takes its own
//!   ([`Run::effective`]).
//! - **The settings a run runs on** are its game's effective settings (`Settings::for_game`;
//!   `super::settings`, Effective settings). No value is shared between two runs.

pub(super) mod facts;
pub(super) mod front;

use backspin_contract::message::GameRun;
use bsp_capture::GameSighting;
use bsp_model::event::EventDef;
use bsp_model::game::GameId;
use bsp_model::settings::Settings;
use bsp_model::time::Timestamp;
use bsp_policy::TriggerPolicy;

use crate::clips::window::EventLog;

use self::facts::MatchFacts;
use self::front::{Rank, Seat};
use super::live::Live;
use super::report::RunReport;
use super::session::Session;

/// The control thread's state of one running game (module doc).
pub(super) struct Run {
    /// The run as the add-ons know it (`super::addons`, Runs).
    pub(super) told: GameRun,
    /// The game's window and process the watcher sees now.
    pub(super) sighting: GameSighting,
    /// When the game was seen in its current process: the start of its push integrations'
    /// silence (`crate::gsi`, Silent; `super::ticks`, Watcher).
    pub(super) game_since: Timestamp,
    pub(super) session: Session,
    /// The settings it runs on (module doc).
    pub(super) settings: Settings,
    pub(super) policy: TriggerPolicy,
    /// The kinds its game declares, and behind them those it declared earlier in this run and no more:
    /// what still reads by the rules before may tell one (`super::games`, New rules).
    pub(super) kinds: Vec<&'static EventDef>,
    pub(super) events: EventLog,
    /// What its sources state of its match (module doc).
    pub(super) facts: MatchFacts,
    /// Its game's match report: the fetch, the clips still to cut, how the last one went.
    pub(super) report: RunReport,
    /// Its replay buffer: running while it holds the capture, else parked, until it is released
    /// (`super::effects`, Release).
    pub(super) live: Option<Live>,
}

impl Run {
    /// The run of `sighting`, seen at `now`, on the settings `sent`; its session has no game yet
    /// and its policy knows no game (`super::clips::name_game`).
    pub(super) fn new(
        sighting: GameSighting,
        sent: &Settings,
        (told, now): (GameRun, Timestamp),
    ) -> Self {
        let settings = sent.for_game(&sighting.game);
        let policy = TriggerPolicy::new(&settings.auto_clips, settings.recording.replay_buffer);
        Self {
            told,
            sighting,
            game_since: now,
            session: Session::default(),
            settings,
            policy,
            kinds: Vec::new(),
            events: EventLog::default(),
            facts: MatchFacts::default(),
            report: RunReport::default(),
            live: None,
        }
    }

    pub(super) fn game(&self) -> &GameId {
        &self.sighting.game
    }

    /// What this run runs on when the recorder sent `sent` (module doc).
    pub(super) fn effective(&self, sent: &Settings) -> Settings {
        sent.for_game(self.game())
    }

    /// The run as the holder rule sees it (`super::front`).
    pub(super) fn seat(&self) -> Seat<'_> {
        Seat {
            game: self.game(),
            rank: Rank::of(self.sighting.found()),
            recording: self.session.recording(),
        }
    }
}
