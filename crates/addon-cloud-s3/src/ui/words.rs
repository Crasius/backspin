//! The page's sentences: the status line and the test's outcome. Plain
//! functions of the model, so their words are tested without a context.

use bsp_addon::message::status::Activity;
use bsp_i18n::t;
use ui_widgets::controls::chips::Tone;

use super::{Model, Restore, Test};

/// The status in one line and its tone (`super`, module doc).
pub(super) fn status(model: &Model) -> (String, Tone) {
    let status = &model.status;
    let waiting = status.waiting;
    match status.activity {
        Activity::Working => {
            // Every clip in flight; a status alone names one.
            let flights = if model.flights.is_empty() {
                status.in_flight.as_slice()
            } else {
                model.flights.as_slice()
            };
            let (done, total) = flights.iter().fold((0_u64, 0_u64), |(done, total), flight| {
                (done.saturating_add(flight.done), total.saturating_add(flight.total))
            });
            let percent = done.saturating_mul(100) / total.max(1);
            let clips = flights.len().max(1);
            (t!("status.working", clips, percent, waiting), Tone::Accent)
        }
        Activity::Paused => (t!("status.paused", waiting), Tone::Neutral),
        Activity::Stopped => {
            let why = status
                .last_problem
                .as_ref()
                .map_or(t!("status.stopped"), |problem| problem.message.as_str());
            (why.to_owned(), Tone::Error)
        }
        Activity::Waiting => match &status.waits_for {
            Some(why) => (t!("status.waiting", why, waiting), Tone::Warning),
            None => (t!("status.up_to_date").to_owned(), Tone::Success),
        },
        Activity::Off => {
            let why = status.waits_for.as_deref().unwrap_or(t!("status.off"));
            (why.to_owned(), Tone::Neutral)
        }
    }
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
pub(super) fn test(model: &Model) -> Option<(String, Tone)> {
    let passed_before = model.target().and_then(|target| target.last_check);
    match (&model.test, passed_before) {
        (Some(Test::Waiting), _) => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        (Some(Test::Testing), _) => Some((t!("test.testing").to_owned(), Tone::Accent)),
        (Some(Test::Passed { can_delete }), _) => Some(passed(*can_delete)),
        (Some(Test::Failed(why)), _) => Some((t!("test.failed", why), Tone::Error)),
        (None, Some(check)) => Some(passed(check.can_delete)),
        (None, None) => None,
    }
}

/// How far "Add to library" is while it runs, and its steps once they are known.
pub(super) fn restoring(restore: &Restore) -> Option<(String, Option<(usize, usize)>)> {
    match *restore {
        Restore::Reading => Some((t!("restore.reading").to_owned(), None)),
        Restore::Clips { done, total } => {
            Some((t!("restore.progress", done, total), Some((done, total))))
        }
        Restore::Ended { .. } => None,
    }
}

/// The line under "Add to library" once it ended, and its tone.
pub(super) fn restored(restore: &Restore) -> Option<(String, Tone)> {
    let Restore::Ended { added, why } = restore else { return None };
    Some(match why {
        Some(why) => (t!("restore.failed", why), Tone::Error),
        None => (t!("restore.added", count = *added), Tone::Success),
    })
}

fn passed(can_delete: bool) -> (String, Tone) {
    let words = if can_delete { t!("test.passed") } else { t!("test.passed_no_delete") };
    (words.to_owned(), Tone::Success)
}
