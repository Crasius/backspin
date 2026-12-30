//! The games' log sources (`GameSource::LogFile`) on the control thread: one
//! `bsp_events::log_tail::LogTailThread` per running game that reads its own log, and the facts
//! its lines state, as facts of the run of that game (`crate::control::run::facts`).
//!
//! - **When.** While a run of the game exists and the game has the source and is not in
//!   `auto_clips.disabled_games` ([`runs_for`]); the control thread follows after every change of
//!   the runs, the catalog or the settings ([`follow`]). No code keys on a game's id: the file and
//!   the line reader come from the game's integration (`bsp_integration::LogDef`). A file whose
//!   place is not known is a `CommandFailed` under the source's label once and is tried again
//!   every [`RETRY_EVERY`] (our own number) while it is wanted, as a stats folder is.
//! - **Facts** ([`update`]), each at its line's own time, mapped from the wall clock to the
//!   engine's by the update's arrival (`crate::stats_files::Arrival`), so a line the game flushed
//!   late still lands where it happened:
//!   - the file reads: the run's matches are stated from now on, so the mode gate shuts until
//!     the log names a match (`crate::control::run::facts`, The mode gate); a failure, or the source's
//!     stop, opens it again, so the game's other sources clip by themselves;
//!   - a match: its start, key, mode and map; a new match is logged once with the raw values
//!     (`VALORANT integration: match mode Deathmatch, map Pearl`), and its facets go to the
//!     facet log (`crate::control::clips::match_stated`); the player back in the menus ends them;
//!   - a round's state goes to the run's trigger policy while the match's mode makes auto clips
//!     (`crate::control::clips::round_stated`); every round's end is kept with its number either way;
//!   - the match's end, and the game's report query, kept with the run's facts for the match
//!     report.
//! - **Routing.** An update counts only while its game's tail runs, whether its run holds the
//!   capture or not; one of a game the user just switched off or that ended is
//!   dropped.
//! - **Seen** ([`LogWatch::seen`], for `super::integrations`): since when each game's file reads,
//!   cleared when it fails, and its failure until it reads again.
//! - **The sink** hands each update to the bounded control channel with `try_send`; a full channel
//!   drops it, logged with the label. Its arrival is stamped with both clocks as its lines are read,
//!   and holds its game (`crate::holds`) until the control thread has taken what they said.

mod watch;

use std::sync::mpsc::{SyncSender, TrySendError};

use bsp_events::log_tail::{LogTailThread, LogUpdate, log_path};
use bsp_i18n::t;
use bsp_integration::{Game, LogDef, LogFact, LogMatch};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::RoundState;
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::settings::AutoClipSettings;
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime};

use crate::stats_files::Arrival;

#[cfg(test)]
pub(in crate::control) use self::watch::tests::Ran;
pub(in crate::control) use self::watch::{LogWatch, LogWorker};
use crate::control::{Control, ControlMessage, clips};
use crate::holds::Hold;

/// How long a game whose tail did not start waits for the next try (module doc, When).
pub(in crate::control) const RETRY_EVERY: TimeSpan = TimeSpan::from_secs(30);

/// Whether `game`'s log source runs (module doc, When).
pub(in crate::control) fn runs_for(game: &GameProfile, auto_clips: &AutoClipSettings) -> bool {
    game.has_source(GameSource::LogFile) && !auto_clips.disabled_games.contains(&game.id)
}

/// "VALORANT integration": what a log game's failures and log lines are reported under.
pub(in crate::control) fn label(game: &GameId) -> String {
    let name = bsp_games::by_id(game).map_or(game.as_str(), |integration| integration.name);
    GameSource::LogFile.label(name)
}

/// Starts and stops the tail threads for the runs' games (module doc, When).
pub(in crate::control) fn follow(control: &mut Control) {
    let wanted: Vec<&'static Game> = control
        .runs
        .iter()
        .filter(|run| {
            let game = control.catalog.by_id(run.game());
            game.is_some_and(|game| runs_for(game, &run.settings.auto_clips))
        })
        .filter_map(|run| control.scope.integration(run.game()))
        .filter(|game| game.log.is_some())
        .collect();
    let (sender, clock) = (control.sender.clone(), control.clock.clone());
    let now = clock.now();
    let (codes, holds) = (control.codes.clone(), control.late.holds.clone());
    let start = |game: &'static Game, def: &'static LogDef| {
        let path = log_path(def).map_err(|why| {
            let every = RETRY_EVERY.as_millis() / 1000;
            t!("source.again", why, every = every.to_string())
        })?;
        let (now, holds, id) = (clock.clone(), holds.clone(), game.game_id());
        let arrive = move || {
            let arrival = Arrival { at: now.now(), wall: now.wall_now() };
            (arrival, holds.hold(&id, arrival.at))
        };
        let own = (game.game_id(), def);
        LogTailThread::start(own, codes(game), path, arrive, sink(sender.clone()))
            .map(|thread| Box::new(thread) as Box<dyn LogWorker>)
            .map_err(|error| t!("source.log_thread", error = error.to_string()))
    };
    let mut failures = Vec::new();
    let fail = |what: &str, reason| failures.push((what.to_owned(), reason));
    let gone = control.log.follow(&wanted, now, start, fail);
    for game in gone {
        if let Some(at) = control.run_of(&game) {
            control.runs[at].facts.unstated();
        }
    }
    for (what, reason) in failures {
        control.fail(&what, reason);
    }
}

/// An update of a tail thread, received at `arrival` (module doc, Facts).
pub(in crate::control) fn update(control: &mut Control, update: LogUpdate, arrival: Arrival) {
    let game = update.game().clone();
    if !control.log.watches(&game) {
        return;
    }
    let run = control.run_of(&game);
    match update {
        LogUpdate::Reading(_) => {
            tracing::info!("{}: the game's log reads", label(&game));
            control.log.reading(&game, arrival.at);
            if let Some(run) = run {
                control.runs[run].facts.stated();
            }
        }
        LogUpdate::Failed(_, reason) => {
            control.log.failed(&game, reason.clone());
            if let Some(run) = run {
                control.runs[run].facts.unstated();
            }
            control.fail(&label(&game), reason);
        }
        LogUpdate::Facts(_, facts) => {
            for fact in facts {
                take(control, &game, fact, arrival);
            }
        }
        LogUpdate::Report(_, query) => {
            let Some(run) = run else { return };
            let facts = &mut control.runs[run].facts;
            let keyed = if facts.key.is_some() { "" } else { ", without its key" };
            let ended = facts.ended.map_or_else(String::new, |at| {
                format!(" at {:.3} s", at.since(Timestamp::default()).as_secs_f64())
            });
            if facts.report.replace(query).is_some() {
                tracing::warn!("{}: the report query before was not taken", label(&game));
            }
            tracing::info!("{}: the match that ended{ended} can be reported{keyed}", label(&game));
        }
    }
}

/// One fact of `game`'s log (module doc, Facts).
fn take(control: &mut Control, game: &GameId, fact: LogFact, arrival: Arrival) {
    match fact {
        LogFact::Match { at, current } => {
            let at = arrival.time_of(at);
            let facets = current.as_ref().map_or(&[][..], |current| current.facets.as_slice());
            clips::match_stated(control, game, at, facets);
            let Some(run) = control.run_of(game) else { return };
            match current {
                Some(current) => entered(control, run, &current, arrival),
                None => control.runs[run].facts.left(),
            }
        }
        LogFact::Round { at, state, round } => {
            let Some(run) = control.run_of(game) else { return };
            // A round's start may be stated for later (`bsp_integration::log`): not clamped.
            let at = mapped(arrival, at);
            if let Some(round) = round.filter(|_| state == RoundState::Over) {
                control.runs[run].facts.round_ended(round, at);
            }
            let held = &control.runs[run];
            if held.facts.admitted(game, &held.settings.integrations) {
                clips::round_stated(control, run, (state, at), arrival.at);
            }
        }
        LogFact::MatchEnded { at } => {
            let Some(run) = control.run_of(game) else { return };
            let at = arrival.time_of(at);
            let facts = &mut control.runs[run].facts;
            facts.match_ended(at);
            let rounds = facts.round_ends.len();
            tracing::info!("{}: the match ended after {rounds} round ends", label(game));
        }
    }
}

/// The engine's time of the wall time `wall` by the clocks of `arrival`, also after the
/// arrival.
fn mapped(arrival: Arrival, wall: WallTime) -> Timestamp {
    let ahead = wall.as_unix_millis().saturating_sub(arrival.wall.as_unix_millis());
    arrival.at + TimeSpan::from_millis(ahead)
}

/// The run at `run` is in the match `current` (module doc, Facts).
fn entered(control: &mut Control, run: usize, current: &LogMatch, arrival: Arrival) {
    let map = current.facets.iter().find(|facet| facet.kind == FacetKind::Map);
    let map = map.map(|facet: &Facet| facet.value.as_str());
    let started = arrival.time_of(current.started);
    let integration = control.scope.integration(control.runs[run].game());
    let Some(mode) = integration.and_then(|game| game.mode(&current.mode)) else {
        tracing::warn!("{}: a mode it does not declare", label(control.runs[run].game()));
        return control.runs[run].facts.left();
    };
    let facts = &mut control.runs[run].facts;
    if facts.entered(started, mode, current.key.as_deref(), map) {
        let game = control.runs[run].game().clone();
        let map = map.unwrap_or("unknown");
        tracing::info!("{}: match mode {}, map {map}", label(&game), current.mode_value);
    }
}

/// A tail thread's sink into the control channel (module doc, The sink).
fn sink(
    sender: SyncSender<ControlMessage>,
) -> impl FnMut(LogUpdate, &(Arrival, Hold)) + Send + 'static {
    move |update, (arrival, hold)| {
        let game = update.game().clone();
        let message = ControlMessage::Log(Box::new(update), *arrival);
        let message = ControlMessage::Late(Box::new(message), hold.again());
        if let Err(TrySendError::Full(_)) = sender.try_send(message) {
            tracing::warn!(
                "the control thread is behind; a log update was dropped: {}",
                label(&game)
            );
        }
    }
}
