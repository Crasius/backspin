//! Detected games on the control thread: games without a profile that the watcher found
//! by its evidence. They record like a catalog game without event sources;
//! this module keeps the catalog, the watcher and the recorder's list (`games.json`) in step.
//!
//! - **Catalog** ([`rebuild_catalog`]): the listed games (the built-in ones, and a test's own,
//!   `super::scope`) with the remembered detected games, built at the start and rebuilt when
//!   those change. The watcher takes it in place, so the run of a detected game outlives a
//!   rebuild. A run whose game the new catalog does not record ends at once, with its sources:
//!   the user turned a detected game off ("Don't record" in the tray).
//! - **Remembering** ([`remember`]): the first sighting of each new run folds into the list (a
//!   new game, a new executable, its `last_seen`) before the run starts, so its clips carry the
//!   detected name; the changed record goes to the recorder as `GameRemembered`. A retarget of
//!   the same run is no new sighting.
//! - **The recorder's list** ([`take_remembered`], `PipelineCommand::RememberedGames`): it comes
//!   before the first settings and after each switch; its switches win, and the records the engine
//!   saw first go back as `GameRemembered`.
//! - **Switched off** ([`follow_switched_off`]): a remembered game the user switched off has no
//!   run, but while the watcher sees its window the status names it
//!   (`PipelineStatus::switched_off`), so the recorder's tray offers "Record `<name>`". A change
//!   publishes the status at once, as a change of the runs does.

use std::sync::PoisonError;

use bsp_capture::GameSighting;
use bsp_model::control::PipelineEvent;
use bsp_model::game::{DetectedGame, GameId, merge_remembered, remember_sighting};
use bsp_model::time::{Clock, Timestamp};

use super::{Control, clips, effects, log_tail, settings, stats, ticks};

/// The catalog from the listed and the remembered detected games (module doc, Catalog).
pub(super) fn rebuild_catalog(control: &mut Control) {
    control.catalog = control.scope.listed().with_detected(&control.detected);
    if let Some(watcher) = control.watcher.as_mut() {
        watcher.set_catalog(control.catalog.clone());
    }
    let catalog = &control.catalog;
    control.waiting.retain(|waiting| catalog.by_id(&waiting.game).is_some());
    let unrecorded = |control: &Control| {
        control.runs.iter().position(|run| control.catalog.by_id(run.game()).is_none())
    };
    let mut ended = false;
    while let Some(at) = unrecorded(control) {
        let game = control.runs[at].game().as_str();
        tracing::info!("the catalog no longer records {game}; its run ends");
        effects::end_run(control, at);
        ended = true;
    }
    if !ended {
        return;
    }
    let now = control.clock.now();
    effects::follow_front(control, now);
    clips::follow_polls(control);
    stats::follow(control);
    log_tail::follow(control);
}

/// Takes the games as they are now when an add-on was switched on or off (`bsp_games::load`): the
/// catalog, each run's kinds and every source of theirs follow. A game whose add-on is off is still
/// recorded, without its sources.
pub(super) fn follow_changed(control: &mut Control) {
    let has_changed = {
        let mut own = control.shared.games_changed.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *own)
    };
    if !has_changed {
        return;
    }
    rebuild_catalog(control);
    for run in 0..control.runs.len() {
        clips::name_game(control, run);
    }
    if let Some(sent) = control.sent.clone() {
        settings::apply_gsi(control, &sent);
        clips::follow_detector(control);
        clips::follow_polls(control);
        stats::follow(control);
        log_tail::follow(control);
    }
}

/// Folds the sighting of a new run into the remembered games (module doc, Remembering).
pub(super) fn remember(control: &mut Control, sighting: &GameSighting) {
    let Some(detection) = sighting.detected.as_ref() else { return };
    let now = control.clock.wall_now();
    let Some(record) = remember_sighting(&mut control.detected, &sighting.game, detection, now)
    else {
        return;
    };
    (control.sink)(PipelineEvent::GameRemembered(record));
    rebuild_catalog(control);
}

/// Takes the recorder's list (module doc, The recorder's list).
pub(super) fn take_remembered(control: &mut Control, remembered: &[DetectedGame]) {
    for record in merge_remembered(&mut control.detected, remembered) {
        (control.sink)(PipelineEvent::GameRemembered(record));
    }
    rebuild_catalog(control);
}

/// Takes the switched-off game the watcher's last scan saw (module doc, Switched off).
pub(super) fn follow_switched_off(control: &mut Control, seen: Option<GameId>, now: Timestamp) {
    if control.switched_off == seen {
        return;
    }
    if let Some(game) = &seen {
        tracing::info!("switched-off game seen: {}", game.as_str());
    }
    control.switched_off = seen;
    ticks::publish_status(control, now, true);
}
