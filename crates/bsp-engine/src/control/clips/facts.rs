//! The run's match facts on the clip path (module doc of `clips`, Rounds and Match modes): a
//! round state a source stated goes to the run's trigger policy, a round start stated for later
//! waits until an event or the clock reaches it, and the mode gate decides whether an event of
//! the run counts (`super::super::run::facts`).

use bsp_model::event::RoundState;
use bsp_model::time::Timestamp;

use super::super::Control;
use super::course::on_round;

/// A round state a source stated of the run at `run` for `at`, which reached the control thread
/// at `now` (module doc of `clips`, Rounds).
pub(in crate::control) fn round_stated(
    control: &mut Control,
    run: usize,
    (state, at): (RoundState, Timestamp),
    now: Timestamp,
) {
    advance_rounds(control, run, at);
    match state {
        RoundState::Playing if at > now => control.runs[run].facts.next_round = Some(at),
        RoundState::Playing | RoundState::Over => on_round(control, run, state, at),
    }
}

/// Hands the run's policy a round start stated for a time that came by `upto` (module doc of
/// `clips`, Rounds).
pub(super) fn advance_rounds(control: &mut Control, run: usize, upto: Timestamp) {
    let facts = &mut control.runs[run].facts;
    if let Some(at) = facts.next_round.filter(|at| *at <= upto) {
        facts.next_round = None;
        on_round(control, run, RoundState::Playing, at);
    }
}

/// Whether the run's mode gate lets its events through now (module doc of `clips`, Match
/// modes); says once per match that its mode makes no auto clips.
pub(super) fn admitted(control: &mut Control, run: usize) -> bool {
    let held = &mut control.runs[run];
    let (game, settings) = (held.sighting.game.clone(), &held.settings.integrations);
    if let Some(mode) = held.facts.say_off(&game, settings) {
        let name = control.catalog.name_of(&game);
        tracing::info!("{name}: auto clips are off in {}", mode.in_a_match.source());
    }
    let held = &control.runs[run];
    held.facts.admitted(&game, &held.settings.integrations)
}
