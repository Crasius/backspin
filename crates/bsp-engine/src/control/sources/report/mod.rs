//! The games' match reports (`GameSource::MatchReport`) on the control thread: a game's
//! publisher states the player's moments of a match after it ended, and that match's auto clips
//! are cut then from the run's replay buffer. The fetch and the replay are `bsp_events::report`;
//! nothing here names a game.
//!
//! - **When** ([`runs_for`]). While the game has a report, is not in
//!   `auto_clips.disabled_games` and the user's switch is on
//!   (`IntegrationSettings::report_on`, the report's own default while the user has not
//!   switched it, `ReportDef::on_by_default`). Off: nothing of the provider is read or dialled,
//!   the hold goes ([`ring_plans`]; `crate::config`, The hold), the game's other sources stay.
//! - **Trigger** ([`tick`]). The game's live source hands over a query once a match is over
//!   (`crate::control::run::facts`, `MatchFacts::report`). The tick takes it and starts one
//!   `bsp_events::report::ReportThread` with the match's times, only for a match whose mode
//!   makes auto clips: by the ended match's own mode, which its facts keep
//!   (`MatchFacts::match_admitted`), and the user's switches when the query arrives. A match
//!   whose mode no source stated fetches nothing.
//! - **Arrival** ([`arrived`]). The thread's sink stamps its one result with both clocks and
//!   sends it to the control channel (a blocking send: the result is never dropped). A result of
//!   a fetch that was replaced is ignored, by its number. The report is cut to its bounds, its
//!   facets go to the facet log for the match's span, its clock is placed on the engine's and
//!   its events are replayed through a trigger policy of their own on the user's rules and
//!   buffer length (`bsp_events::report::replay`). Each request also gets the run's live events
//!   inside its window of kinds the report did not bring (a bookmark).
//! - **The cut** ([`cut`]). The requests wait on the run, oldest first, and each tick hands the
//!   next ones to the clip path of every auto clip, two at a time.
//! - **A long recording**: the run keeps the spans of its last
//!   [`RECORDINGS_KEPT`] recordings, read from its session on every tick. A report event inside
//!   one makes no clip; a recording that still runs gets it as a marker.
//! - **No report** ([`reason`]): all or nothing per match. A failure makes no clip, is one
//!   `CommandFailed` under the source's label, one log line, and the source's problem until the
//!   next match starts. Its states for the status ([`RunReport::outcome`]): waiting from the
//!   game's start and through every match and fetch, receiving from a report that read until
//!   the next match starts.
//! - **Log.** One line per match when its cut is done ([`cut`]). The I/O's notes (kinds of
//!   failures, no content) are logged as they come. No secret reaches this module: the fetch's
//!   texts are made of the provider's name and a failure's kind (`bsp_events::report`).

mod cut;

use std::collections::VecDeque;

use bsp_events::report::replay::{self, MatchTimes, Recorded, Replay};
use bsp_events::report::{NoReport, ReportThread, ReportUpdate, bounds};
use bsp_i18n::t;
use bsp_integration::{Game, MatchReport, ReportDef};
use bsp_model::game::{GameId, GameProfile, GameSource};
use bsp_model::ids::ClipId;
use bsp_model::settings::Settings;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_policy::ClipRequest;

use crate::config::{self, RingPlan};
use crate::detect;
use crate::stats_files::Arrival;

use self::cut::Tally;
pub(in crate::control) use self::cut::{buffer_ended, cut_dropped, cut_missed, cut_reported};
use super::integrations;
use crate::control::{Control, ControlMessage, clips};

/// The recordings whose spans a run keeps (module doc, A long recording); our own.
pub(in crate::control) const RECORDINGS_KEPT: usize = 16;

/// What a run keeps for its game's match report (module doc).
#[derive(Default)]
pub(in crate::control) struct RunReport {
    /// The match the outcome below is of: a new one clears it.
    of_match: Option<Timestamp>,
    fetch: Option<Fetch>,
    /// The numbers of the fetches started, for [`Fetch::number`].
    fetches: u64,
    /// Fetch threads that handed their result over or were stopped, until they ended.
    ended: Vec<ReportThread>,
    /// The clips of the last report still to cut, oldest first (module doc, The cut).
    queue: VecDeque<ClipRequest>,
    /// The report's clip jobs with the disk thread.
    cutting: Vec<ClipId>,
    tally: Option<Tally>,
    /// How the last finished match's report went, until the next match starts.
    outcome: Option<Result<(), String>>,
    /// The spans of the run's last recordings, oldest first (module doc, A long recording).
    recorded: Vec<Recorded>,
}

impl RunReport {
    /// How the last finished match's report went: `None` while none is in or a match runs
    /// (module doc, No report).
    pub(in crate::control) fn outcome(&self) -> Option<&Result<(), String>> {
        self.outcome.as_ref()
    }
}

/// A fetch in flight with what the game's live source timed of its match.
struct Fetch {
    number: u64,
    thread: ReportThread,
    times: MatchTimes,
}

/// Whether `game`'s match report runs, `integration` being its integration (module doc, When).
pub(in crate::control) fn runs_for(
    game: &GameProfile,
    integration: Option<&Game>,
    settings: &Settings,
) -> bool {
    !settings.auto_clips.disabled_games.contains(&game.id)
        && detect::report_switched_on(game, integration, settings)
}

/// The report of the game of the run at `at`, while it runs.
fn def_of(control: &Control, at: usize) -> Option<&'static ReportDef> {
    let run = &control.runs[at];
    let profile = control.catalog.by_id(run.game())?;
    let integration = control.scope.integration(run.game())?;
    let def = integration.report.as_ref()?;
    runs_for(profile, Some(integration), &run.settings).then_some(def)
}

/// How long a match the ring of the run at `at` should hold: its report's, while it runs.
pub(in crate::control) fn hold_for(control: &Control, at: usize) -> Option<TimeSpan> {
    def_of(control, at).map(|def| def.holds)
}

/// The user's plan of the ring of the run at `at` and the plan that holds a match, while its
/// report asks for one (`crate::config`, The hold).
pub(in crate::control) fn ring_plans(control: &Control, at: usize) -> (RingPlan, Option<RingPlan>) {
    let settings = &control.runs[at].settings;
    let plan = |hold| config::ring_plan(&settings.recording, &settings.audio, hold);
    (plan(None), hold_for(control, at).map(|hold| plan(Some(hold))))
}

/// "VALORANT match data": what a report's failures and log lines are reported under.
fn label(control: &Control, game: &GameId) -> String {
    GameSource::MatchReport.label(control.catalog.name_of(game))
}

/// Every run's report on a wake (module doc, Trigger, The cut, A long recording).
pub(in crate::control) fn tick(control: &mut Control, now: Timestamp) {
    for at in 0..control.runs.len() {
        follow_recordings(control, at, now);
        follow_match(control, at);
        trigger(control, at);
        cut::cut(control, at);
    }
}

/// Keeps the span of the recording of the run at `at` (module doc, A long recording).
fn follow_recordings(control: &mut Control, at: usize, now: Timestamp) {
    let run = &mut control.runs[at];
    let recording = run.session.recording();
    let open = run.report.recorded.last_mut().filter(|span| span.until.is_none());
    match (recording, open) {
        (true, None) => {
            if run.report.recorded.len() >= RECORDINGS_KEPT {
                run.report.recorded.remove(0);
            }
            run.report.recorded.push(Recorded { since: now, until: None });
        }
        (false, Some(span)) => span.until = Some(now),
        (true, Some(_)) | (false, None) => {}
    }
}

/// Clears the outcome of the match before when a new one started in the run at `at`, and
/// joins the fetch threads that ended.
fn follow_match(control: &mut Control, at: usize) {
    let run = &mut control.runs[at];
    let started = run.facts.started;
    if run.facts.mode().is_some() && run.report.of_match != started {
        run.report.of_match = started;
        run.report.outcome = None;
    }
    let (ended, running): (Vec<_>, Vec<_>) =
        std::mem::take(&mut run.report.ended).into_iter().partition(ReportThread::is_finished);
    run.report.ended = running;
    ended.into_iter().for_each(ReportThread::join);
}

/// Starts the fetch of the match the live source of the run at `at` handed a query for (module
/// doc, Trigger).
fn trigger(control: &mut Control, at: usize) {
    let game = control.runs[at].game().clone();
    // A game without a report leaves its facts alone; a report that is switched off drops the
    // query, so a match of before is not asked for when the user switches it on.
    let declared = control.scope.integration(&game).is_some_and(|game| game.report.is_some());
    let Some(query) = control.runs[at].facts.report.take_if(|_| declared) else { return };
    let Some(def) = def_of(control, at) else { return };
    let label = label(control, &game);
    let run = &mut control.runs[at];
    let facts = &run.facts;
    if !facts.match_admitted(&game, &run.settings.integrations) {
        tracing::info!("{label}: not asked for, the match's mode makes no auto clips");
        return;
    }
    let times = MatchTimes {
        started: facts.started,
        ended: facts.ended,
        round_ends: facts.round_ends.clone(),
    };
    run.report.fetches += 1;
    let number = run.report.fetches;
    let Some(code) = control.scope.integration(&game).map(|game| (control.codes)(game)) else {
        return;
    };
    let (sender, clock) = (control.sender.clone(), control.clock.clone());
    let sink = move |update: ReportUpdate| {
        let arrival = Arrival { at: clock.now(), wall: clock.wall_now() };
        // A closed channel is the engine's end; nobody waits for the report any more.
        let _closed = sender.send(ControlMessage::Report(Box::new(update), number, arrival));
    };
    match ReportThread::start(game, def, code, query, sink) {
        Ok(thread) => {
            tracing::info!(
                "{label}: asking {} for the match that ended, {} round ends timed",
                def.provider,
                times.round_ends.len()
            );
            let before = run.report.fetch.replace(Fetch { number, thread, times });
            if let Some(mut before) = before {
                tracing::warn!("{label}: the fetch of the match before was still running");
                before.thread.stop();
                run.report.ended.push(before.thread);
            }
        }
        Err(error) => failed(control, at, t!("report.not_started", error = error.to_string())),
    }
}

/// The result of fetch `number` of a run of `update`'s game arrived (module doc, Arrival).
pub(in crate::control) fn arrived(
    control: &mut Control,
    update: ReportUpdate,
    number: u64,
    arrival: Arrival,
) {
    let ReportUpdate { game, outcome, attempts, notes } = update;
    let label = label(control, &game);
    for note in &notes {
        tracing::info!("{label}: {note}");
    }
    let Some(at) = control.run_of(&game) else { return };
    let report = &mut control.runs[at].report;
    let Some(fetch) = report.fetch.take_if(|fetch| fetch.number == number) else { return };
    report.ended.push(fetch.thread);
    let Some(def) = def_of(control, at) else {
        tracing::info!("{label}: a report arrived after its source was switched off");
        return;
    };
    match outcome {
        Err(why) => failed(control, at, reason(def.provider, &why)),
        Ok(stated) => {
            tracing::info!("{label}: the report read after {attempts} attempt(s)");
            read(control, at, (def, stated), &fetch.times, arrival);
        }
    }
}

/// Why a match has no report, as the user reads it (module doc, No report).
fn reason(provider: &str, why: &NoReport) -> String {
    match why {
        NoReport::NotInTime => t!("report.not_in_time", provider),
        NoReport::Refused => t!("report.refused", provider),
        NoReport::Busy => t!("report.busy", provider),
        NoReport::Failed(why) => t!("report.failed", why),
    }
}

/// The match of the run at `at` has no report: `reason` once, as its source's problem.
fn failed(control: &mut Control, at: usize, reason: String) {
    let label = label(control, control.runs[at].game());
    control.runs[at].report.outcome = Some(Err(reason.clone()));
    control.fail(&label, reason);
}

/// Replays `stated` for the run at `at` and queues its clips (module doc, Arrival).
fn read(
    control: &mut Control,
    at: usize,
    (def, stated): (&'static ReportDef, MatchReport<String>),
    times: &MatchTimes,
    arrival: Arrival,
) {
    let game = control.runs[at].game().clone();
    let label = label(control, &game);
    let kinds = control.scope.integration(&game).map_or(&[][..], |game| game.events);
    let sent = stated.events.len();
    let stated = stated.received(kinds);
    let undeclared = sent - stated.events.len();
    if undeclared > 0 {
        tracing::warn!("{label}: {undeclared} events of kinds the game does not declare");
    }
    let (stated, cut) = bounds::bound(stated, kinds);
    if !cut.is_empty() {
        tracing::warn!("{label}: the report was cut to its bounds: {cut:?}");
    }
    let zero_wall = stated.zero_wall.map(|wall| arrival.time_of(wall));
    let Some(alignment) = replay::align(&stated, times, def.anchor_lag, zero_wall) else {
        return failed(control, at, t!("report.not_aligned", provider = def.provider));
    };
    if let (Some(started), Some(ended), false) =
        (times.started, times.ended, stated.facets.is_empty())
    {
        clips::run_played(control, &game, (started, ended), stated.facets.clone());
    }
    let run = &control.runs[at];
    let replayed = replay::replay(&Replay {
        report: &stated,
        times,
        alignment: &alignment,
        auto_clips: &run.settings.auto_clips,
        buffer: run.settings.recording.replay_buffer,
        game: &game,
        kinds,
        recorded: &run.report.recorded,
    });
    if let Some((_, recording)) =
        control.recording.as_ref().filter(|_| control.holder() == Some(at))
    {
        replayed.marks.iter().for_each(|mark| recording.mark(*mark));
    }
    let mut requests = replayed.requests;
    for request in &mut requests {
        mark_live(request, &run.events);
    }
    tracing::info!(
        "{label}: {} events, {} replayed, {} marked in a recording, {} inside a finished one, {} \
         without a time, {} clips dropped beyond the bound; {:?}",
        stated.events.len(),
        replayed.fed,
        replayed.marks.len(),
        replayed.recorded,
        replayed.unplaced,
        replayed.requests_dropped,
        replayed.stats
    );
    let last = stated.events.iter().filter_map(|event| event.at).max();
    let tally = Tally::new(&alignment, stated.events.len(), requests.len());
    let report = &mut control.runs[at].report;
    report.queue = requests.into();
    report.tally = Some(tally);
    report.outcome = Some(Ok(()));
    if let Some(last) = last {
        integrations::saw(control, &game, GameSource::MatchReport, alignment.zero + last);
    }
}

/// Adds the run's live events inside `request`'s window of kinds it holds none of (module doc,
/// Arrival).
fn mark_live(request: &mut ClipRequest, live: &crate::clips::window::EventLog) {
    let brought = |kind| request.markers.iter().any(|marker| marker.kind == kind);
    let more: Vec<_> =
        live.within(request.start, request.end).filter(|event| !brought(event.kind)).collect();
    request.markers.extend(more);
    request.markers.sort_by_key(|marker| marker.time);
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod valorant_tests;
