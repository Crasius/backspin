//! The paced cut of a match report's clips (`super`, The cut).
//!
//! - **Two at a time.** The requests wait on the run, oldest first; each tick hands them to the
//!   clip path of every auto clip (`crate::control::clips`) while fewer than [`CUT_AT_ONCE`] of
//!   them are with the disk thread, so a manual clip always finds room in its queue and at most
//!   two snapshots hold ring slots. A job the disk thread refused stays first.
//! - **Missed.** A request the ring holds nothing of is counted as missed. When the cut is done
//!   and the ring did not hold a match (a buffer in memory, a hold that was not taken), the
//!   missed rounds are one notice, not the source's problem.
//! - **A buffer that ends** ([`buffer_ended`]) drops the queue, counted and logged.
//! - **Log.** One line per match when its cut is done: events, clips queued, saved and missed,
//!   how the clocks were aligned and how far the anchors spread.

use bsp_events::report::replay::{Alignment, Method};
use bsp_i18n::t;
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;

use super::label;
use crate::control::Control;
use crate::control::clips;
use crate::control::cuts::Saved;

/// The most clip jobs of a report with the disk thread at once (module doc); our own.
pub(super) const CUT_AT_ONCE: usize = 2;

/// What became of one match's report, for its log line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tally {
    events: usize,
    queued: usize,
    saved: usize,
    missed: usize,
    method: Method,
    spread: TimeSpan,
}

impl Tally {
    /// The tally of a report of `events` events whose replay queued `queued` clips.
    pub(super) fn new(alignment: &Alignment, events: usize, queued: usize) -> Self {
        let (method, spread) = (alignment.method, alignment.spread());
        Self { events, queued, saved: 0, missed: 0, method, spread }
    }
}

/// Hands the next queued clips of the run at `at` to the clip path (module doc).
pub(super) fn cut(control: &mut Control, at: usize) {
    while control.runs[at].report.cutting.len() < CUT_AT_ONCE {
        let Some(request) = control.runs[at].report.queue.front().cloned() else { break };
        let saved = clips::cut_auto(control, at, &request);
        let report = &mut control.runs[at].report;
        match saved {
            // The disk thread's queue is full: the request stays first.
            Err(_) => break,
            Ok(Saved::Clip(id)) => {
                report.cutting.push(id);
                report.tally.iter_mut().for_each(|tally| tally.saved += 1);
            }
            Ok(Saved::NotOnScreen | Saved::Skipped) => {
                report.tally.iter_mut().for_each(|tally| tally.missed += 1);
            }
        }
        report.queue.pop_front();
    }
    let report = &mut control.runs[at].report;
    if report.queue.is_empty()
        && report.cutting.is_empty()
        && let Some(tally) = report.tally.take()
    {
        done(control, at, tally);
    }
}

/// The cut of the run at `at` is done: its log line, and the notice of the rounds a buffer of
/// the user's length no longer held (module doc, Log).
fn done(control: &Control, at: usize, tally: Tally) {
    let run = &control.runs[at];
    let label = label(control, run.game());
    let Tally { events, queued, saved, missed, method, spread } = tally;
    tracing::info!(
        "{label}: {events} events, {queued} clips queued, {saved} saved, {missed} missed; \
         aligned by {method:?}, spread {spread}"
    );
    let held = run.live.as_ref().is_some_and(|live| live.held().is_some());
    if missed > 0 && !held {
        control.fail(&label, t!("report.missed", missed));
    }
}

/// The disk thread reported the clip `id` (`crate::control::clips`, Disk reports): room for the next.
pub(in crate::control) fn cut_reported(control: &mut Control, id: ClipId) {
    for run in &mut control.runs {
        run.report.cutting.retain(|cutting| *cutting != id);
    }
}

/// The clip `id` waited for its last moment and is not saved after all (`crate::control::cuts`): room
/// for the next, and one missed if it was a report's.
pub(in crate::control) fn cut_missed(control: &mut Control, id: ClipId) {
    for run in &mut control.runs {
        let report = &mut run.report;
        if report.cutting.contains(&id)
            && let Some(tally) = report.tally.as_mut()
        {
            tally.saved -= 1;
            tally.missed += 1;
        }
    }
    cut_reported(control, id);
}

/// The auto clips per day dropped a clip of `game`, which reports no id: the oldest job of the
/// game's report counts as back.
pub(in crate::control) fn cut_dropped(control: &mut Control, game: &GameId) {
    if let Some(run) = control.run_of(game)
        && !control.runs[run].report.cutting.is_empty()
    {
        control.runs[run].report.cutting.remove(0);
    }
}

/// The buffer of the run at `at` ends (module doc): what its report still had to cut
/// is dropped.
pub(in crate::control) fn buffer_ended(control: &mut Control, at: usize) {
    let label = label(control, control.runs[at].game());
    let report = &mut control.runs[at].report;
    let dropped = report.queue.len();
    report.queue.clear();
    report.cutting.clear();
    if let Some(tally) = report.tally.take() {
        tracing::warn!(
            "{label}: the replay buffer ended before the cut was done: {dropped} of {} clips \
             dropped, {} saved, {} missed",
            tally.queued,
            tally.saved,
            tally.missed
        );
    }
}
