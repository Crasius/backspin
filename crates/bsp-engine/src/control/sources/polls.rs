//! The poll sources of the runs' games on the control thread (`crate::poll`): their threads follow
//! the runs and the settings ([`follow`]), and what they hear becomes events of the run of their
//! game ([`update`]).
//!
//! - **Routing.** An update's events count only while a run of its game exists and runs its poll
//!   source (`poll::runs_for`). Every update feeds the game's code either way, so its baseline
//!   stays current, and states the match's facets (`clips`, Facets).
//! - **The sink** stamps each update on arrival and hands it to the bounded control channel with
//!   `try_send`; a full channel drops it, logged with the game's label.

use std::sync::mpsc::{SyncSender, TrySendError};

use bsp_events::poll::{PollThread, PollUpdate};
use bsp_integration::Game;
use bsp_model::game::{GameId, GameSource};
use bsp_model::time::{Clock, Timestamp};

use crate::clock::SharedClock;
use crate::control::{Control, ControlMessage, clips};
use crate::poll;

/// An update of a poll thread, received at `at` (module doc).
pub(in crate::control) fn update(control: &mut Control, update: &PollUpdate, at: Timestamp) {
    let routed = routes(control, update.game());
    let mut events = Vec::new();
    let mut failure = None;
    let fail = |what: &str, reason| failure = Some((what.to_owned(), reason));
    control.polls.take(update, at, |event| events.push(event), fail);
    let holder = control.front.holder().cloned();
    let Control { facets, polls, recording, .. } = control;
    let game = update.game();
    let began = facets.follow(game, at, |kind| polls.facet(game, kind));
    clips::tell_recording(recording.as_ref(), holder.as_ref(), (game, at), began);
    // An API that is silent states nothing: the match may go on.
    if matches!(update, PollUpdate::Said(..)) {
        clips::follow_opening(control, game, at);
    }
    let Some(run) = routed else { return };
    if let Some((what, reason)) = failure {
        control.fail(&what, reason);
    }
    control.known.reads(if let PollUpdate::Said(_, said) = update { said.step } else { None });
    for event in events {
        clips::on_source_event(control, run, GameSource::LocalApiPoll, event);
    }
    control.known.reads(None);
}

/// Starts and stops the poll threads for the runs' games (module doc).
pub(in crate::control) fn follow(control: &mut Control) {
    let wanted: Vec<_> = control
        .runs
        .iter()
        .flat_map(|run| poll::wanted(control.catalog.by_id(run.game()), &run.settings.auto_clips))
        .collect();
    let (sender, clock) = (control.sender.clone(), control.clock.clone());
    let codes = control.codes.clone();
    let start = |game: &'static Game, def| {
        let now = clock.clone();
        let sink = self::sink(sender.clone(), clock.clone());
        PollThread::start(game.game_id(), def, codes(game), move || now.now(), sink)
    };
    let mut failures = Vec::new();
    control.polls.follow(&wanted, start, |what, reason| failures.push((what.to_owned(), reason)));
    for (what, reason) in failures {
        control.fail(&what, reason);
    }
}

/// A poll thread's sink: each update stamped on arrival into the control channel (crate
/// `poll`, Not a pipeline thread).
fn sink(
    sender: SyncSender<ControlMessage>,
    clock: SharedClock,
) -> impl FnMut(PollUpdate) + Send + 'static {
    move |update: PollUpdate| {
        let message = ControlMessage::Poll(Box::new(update), clock.now());
        if let Err(TrySendError::Full(ControlMessage::Poll(update, _))) = sender.try_send(message) {
            tracing::warn!(
                "the control thread is behind; a poll update was dropped: {}",
                poll::label(update.game())
            );
        }
    }
}

/// The run of `game` whose poll events it routes (module doc).
fn routes(control: &Control, game: &GameId) -> Option<usize> {
    let run = control.run_of(game)?;
    let profile = control.catalog.by_id(game)?;
    poll::runs_for(profile, &control.runs[run].settings.auto_clips).then_some(run)
}
