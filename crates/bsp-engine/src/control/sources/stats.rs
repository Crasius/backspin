//! The stats-files sources of the runs' games on the control thread (`crate::stats_files`):
//! their threads follow the runs and the settings ([`follow`]), and their updates become events
//! of the run of their game and captions of its clips ([`update`]).
//!
//! - **Routing.** An update counts only while its game is watched (`StatsWatch::take`), which it
//!   is while a run of it exists, whether that run holds the capture or not: a highscore whose
//!   file is read after the user tabbed out goes to its own run. One of a game the
//!   user just switched off or that ended is dropped. A highscore goes the way of the other
//!   sources' events (`clips`, Events) and its title into the run's recent events' captions
//!   (`crate::clips::window`, Titles); a failure is a `CommandFailed` under the source's label.
//!   Every run's facets are logged for the time it was played, before its highscore is routed
//!   (`clips`, Facets).
//! - **The sink** stamps each update on arrival with both clocks ([`Arrival`]) and hands it to
//!   the bounded control channel with `try_send`; a full channel drops it, logged with the label.
//!   The thread holds its game from the look that finds a new file until its runs are told, and each
//!   run until it is taken (`crate::holds`): a game that is closed right after its last run is still
//!   there for it (`super::super::late`, The end of a game).

use std::sync::mpsc::{SyncSender, TrySendError};

use bsp_events::stats_files::{StatsRoots, StatsThread, StatsUpdate, find_stats, local_low};
use bsp_i18n::t;
use bsp_integration::{Game, StatsDef};
use bsp_model::game::GameSource;
use bsp_model::time::Clock;

use crate::clock::SharedClock;
use crate::holds::Hold;
use crate::stats_files::{self, Arrival};

use crate::control::{Control, ControlMessage, clips};

/// Starts and stops the stats threads for the runs' games (`crate::stats_files`, When).
pub(in crate::control) fn follow(control: &mut Control) {
    let wanted: Vec<&'static Game> = control
        .runs
        .iter()
        .filter_map(|run| {
            let game = control.catalog.by_id(run.game());
            stats_files::wanted(game, &run.settings.auto_clips)
        })
        .collect();
    let (sender, clock) = (control.sender.clone(), control.clock.clone());
    let now = clock.now();
    let (codes, holds) = (control.codes.clone(), control.late.holds.clone());
    let start = |game: &'static Game, def: &'static StatsDef| {
        let roots = StatsRoots { steam: bsp_store::steam::steam_folder(), local_low: local_low() };
        let place = find_stats(game, &roots).map_err(|why| {
            let every = stats_files::RETRY_EVERY.as_millis() / 1000;
            t!("source.again", why, every = every.to_string())
        })?;
        let (holds, id, arrival) = (holds.clone(), game.game_id(), clock.clone());
        let arrive = move || holds.hold(&id, arrival.now());
        let sink = sink(sender.clone(), clock.clone());
        StatsThread::start(game.game_id(), (def, codes(game)), place, arrive, sink)
            .map_err(|error| t!("source.stats_thread", error = error.to_string()))
    };
    let mut failures = Vec::new();
    let fail = |what: &str, reason| failures.push((what.to_owned(), reason));
    control.stats.follow(&wanted, now, start, fail);
    for (what, reason) in failures {
        control.fail(&what, reason);
    }
}

/// An update of a stats thread, received at `arrival` (module doc, Routing).
pub(in crate::control) fn update(control: &mut Control, update: StatsUpdate, arrival: Arrival) {
    let game = update.game().clone();
    let mut run = None;
    let mut highscore = None;
    let mut failure = None;
    let played = |span, facets| run = Some((span, facets));
    let out = |event, title| highscore = Some((event, title));
    let fail = |what: &str, reason| failure = Some((what.to_owned(), reason));
    control.stats.take(update, arrival, played, out, fail);
    if let Some((what, reason)) = failure {
        control.fail(&what, reason);
    }
    if let Some((span, facets)) = run {
        clips::run_played(control, &game, span, facets);
    }
    if let Some(((event, title), at)) = highscore.zip(control.run_of(&game)) {
        control.runs[at].events.caption(event.time, title);
        clips::on_source_event(control, at, GameSource::StatsFiles, event);
    }
}

/// A stats thread's sink: each update stamped on arrival into the control channel (module doc,
/// The sink).
pub(super) fn sink(
    sender: SyncSender<ControlMessage>,
    clock: SharedClock,
) -> impl FnMut(StatsUpdate, Option<&Hold>) + Send + 'static {
    move |update, hold| {
        let game = update.game().clone();
        let arrival = Arrival { at: clock.now(), wall: clock.wall_now() };
        let message = ControlMessage::Stats(Box::new(update), arrival);
        let message = match hold {
            Some(hold) => ControlMessage::Late(Box::new(message), hold.again()),
            None => message,
        };
        if let Err(TrySendError::Full(_)) = sender.try_send(message) {
            tracing::warn!(
                "the control thread is behind; a stats update was dropped: {}",
                stats_files::label(&game)
            );
        }
    }
}
