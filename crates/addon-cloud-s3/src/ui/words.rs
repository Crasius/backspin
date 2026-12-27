//! The page's sentences: the status line, the test's outcome and the line's numbers. Plain
//! functions of the model, so their words are tested without a context.

use bsp_addon::message::status::Activity;
use bsp_cloud::settings::LineMeasurement;
use bsp_i18n::{Value, t};
use bsp_model::units::Bitrate;
use ui_widgets::controls::chips::Tone;

use super::speed::{Run, Speed};
use super::{Model, Restore, Test};

/// A rate in Mbit/s with one decimal under 10 and none above ("4.2 Mbit/s", "38 Mbit/s").
pub(super) fn mbit(rate: Bitrate) -> String {
    let mbps = f64::from(rate.as_bps()) / 1_000_000.0;
    t!("rate.mbit", rate = Value::decimal(mbps, usize::from(mbps < 10.0)))
}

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

/// What the speed test measured, in one line: the upload rate to the bucket, over as many
/// connections as the uploads use (it never sets the speed limit, which is the
/// user's alone), and when, in local time (`super::speed`, Done).
pub(super) fn measured(found: Option<LineMeasurement>, speed: &Speed) -> String {
    let Some(found) = found else {
        return t!("speed.never").to_owned();
    };
    let at = found.at.with_offset_minutes(speed.offset_minutes).to_civil();
    let today = speed.local_now.to_civil();
    let (rate, time) = (mbit(found.upload), format!("{:02}:{:02}", at.hour, at.minute));
    if (at.year, at.month, at.day) == (today.year, today.month, today.day) {
        t!("speed.measured_today", rate, time)
    } else {
        t!("speed.measured", rate, day = at.day, month = month(at.month), time)
    }
}

/// The short name of the month `number`, from 1.
fn month(number: u8) -> &'static str {
    let names = [
        t!("month.jan"),
        t!("month.feb"),
        t!("month.mar"),
        t!("month.apr"),
        t!("month.may"),
        t!("month.jun"),
        t!("month.jul"),
        t!("month.aug"),
        t!("month.sep"),
        t!("month.oct"),
        t!("month.nov"),
        t!("month.dec"),
    ];
    names.get(usize::from(number).saturating_sub(1)).copied().unwrap_or_default()
}

/// The line under a running or waiting speed test (`super::speed`, While it runs).
pub(super) fn running(run: &Run) -> String {
    match run {
        Run::Waiting(why) => why.clone(),
        Run::Starting => t!("speed.starting").to_owned(),
        Run::Uploading { left, rate: Some(rate) } => {
            t!("speed.uploading_at", rate = mbit(*rate), left = *left)
        }
        Run::Uploading { left, rate: None } => t!("speed.uploading", left = *left),
        Run::Reading { left } => t!("speed.reading", left = *left),
    }
}

/// The line speed's hint: where the speed comes from and what busy means, in one read.
pub(super) fn line(typed: bool) -> String {
    let free = 100 - bsp_cloud::settings::NetworkLimits::BUSY_SHARE_PERCENT;
    if typed { t!("network.typed", free) } else { t!("network.tested", free) }
}
