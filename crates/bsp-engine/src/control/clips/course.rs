//! A run's course on the clip path (module doc of `clips`, Facets and Rounds): the
//! facets a source states of its match file the holder's running recording and open a match of
//! its course, and a round state reaches the run's policy and that recording's course.

use bsp_model::clip::Facet;
use bsp_model::event::RoundState;
use bsp_model::game::GameId;
use bsp_model::time::Timestamp;

use super::super::Control;
use super::decide;
use crate::recording::RecordingRun;

/// A finished run of `game` stated `facets` from `span.0` to `span.1` (module doc, Facets).
pub(in crate::control) fn run_played(
    control: &mut Control,
    game: &GameId,
    span: (Timestamp, Timestamp),
    facets: Vec<Facet>,
) {
    let holder = control.front.holder().cloned();
    let Control { facets: log, recording, .. } = control;
    let held = log.held(game, span, facets);
    tell_recording(recording.as_ref(), holder.as_ref(), (game, span.0), held);
    if let Some(run) = control.run_of(game) {
        control.addons.played(control.runs[run].told.id);
    }
}

/// A source of `game` states the match it follows at `at` with `stated` (module doc, Facets);
/// an empty list ends the match's stretch.
pub(in crate::control) fn match_stated(
    control: &mut Control,
    game: &GameId,
    at: Timestamp,
    stated: &[Facet],
) {
    let holder = control.front.holder().cloned();
    let Control { facets, recording, .. } = control;
    let value = |kind| stated.iter().find(|facet| facet.kind == kind).map(|f| f.value.as_str());
    let began = facets.follow(game, at, value);
    tell_recording(recording.as_ref(), holder.as_ref(), (game, at), began);
    follow_opening(control, game, at);
}

/// The add-ons hear in which match `game` is after its source stated it at `at`: one whose
/// recording the user stopped may record the next one (`crate::control::addons`).
pub(in crate::control) fn follow_opening(control: &Control, game: &GameId, at: Timestamp) {
    if let Some(run) = control.run_of(game) {
        control.addons.stated(control.runs[run].told.id, at, control.facets.open(game));
    }
}

/// A stretch of `game`'s facets `began` at `at`: a running recording of that game, the
/// holder's, is filed under it from now on (`crate::clips::facets`, A recording's facets) and
/// logs it as a match of its course.
pub(in crate::control) fn tell_recording(
    recording: Option<&(u64, RecordingRun)>,
    holder: Option<&GameId>,
    (game, at): (&GameId, Timestamp),
    began: Option<&[Facet]>,
) {
    if let (Some((_, recording)), Some(facets)) = (recording, began)
        && holder == Some(game)
    {
        recording.set_facets(facets);
        recording.mark_match(facets, at);
    }
}

/// A round state of the run at `run` at `at`: to its policy, and to the holder's running
/// recording's course (module doc, Rounds).
pub(super) fn on_round(control: &mut Control, run: usize, state: RoundState, at: Timestamp) {
    decide(control, run, |policy| policy.on_round(state, at));
    if control.holder() == Some(run)
        && let Some((_, recording)) = control.recording.as_ref()
    {
        recording.mark_round(state, at);
    }
}
