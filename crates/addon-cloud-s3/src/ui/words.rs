//! The page's sentences: the status line, the test's outcome and the line's numbers. Plain
//! functions of the model, so their words are tested without a context.

use bsp_addon::message::status::Activity;
use bsp_cloud::settings::LineMeasurement;
use bsp_model::units::Bitrate;
use ui_widgets::controls::chips::Tone;

use super::speed::{Run, Speed};
use super::{Model, Test};

/// A rate in Mbit/s with one decimal under 10 and none above ("4.2 Mbit/s", "38 Mbit/s").
pub(super) fn mbit(rate: Bitrate) -> String {
    let mbps = f64::from(rate.as_bps()) / 1_000_000.0;
    if mbps < 10.0 { format!("{mbps:.1} Mbit/s") } else { format!("{mbps:.0} Mbit/s") }
}

/// The status in one line and its tone (`super`, module doc).
pub(super) fn status(model: &Model) -> (String, Tone) {
    let status = &model.status;
    let waiting = match status.waiting {
        0 => String::new(),
        1 => " One clip waits.".to_owned(),
        count => format!(" {count} clips wait."),
    };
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
            let what = match flights.len() {
                0 | 1 => "a clip".to_owned(),
                count => format!("{count} clips"),
            };
            (format!("Uploading {what}, {percent} % done.{waiting}"), Tone::Accent)
        }
        Activity::Paused => (format!("Uploads are paused.{waiting}"), Tone::Neutral),
        Activity::Stopped => {
            let why = status
                .last_problem
                .as_ref()
                .map_or("A problem stops the uploads.", |p| p.message.as_str());
            (why.to_owned(), Tone::Error)
        }
        Activity::Waiting => match &status.waits_for {
            Some(why) => (format!("Waiting: {why}{waiting}"), Tone::Warning),
            None => ("Up to date. Nothing waits.".to_owned(), Tone::Success),
        },
        Activity::Off => match &status.waits_for {
            Some(why) => (why.clone(), Tone::Neutral),
            None => ("Set up where clips go to start.".to_owned(), Tone::Neutral),
        },
    }
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
pub(super) fn test(model: &Model) -> Option<(String, Tone)> {
    let passed_before = model.target().and_then(|target| target.last_check);
    match (&model.test, passed_before) {
        (Some(Test::Waiting), _) => {
            Some(("Saved. The test runs when no game is running.".to_owned(), Tone::Neutral))
        }
        (Some(Test::Testing), _) => Some(("Testing the connection…".to_owned(), Tone::Accent)),
        (Some(Test::Passed { can_delete }), _) => Some(passed(*can_delete)),
        (Some(Test::Failed(why)), _) => Some((format!("The test failed: {why}"), Tone::Error)),
        (None, Some(check)) => Some(passed(check.can_delete)),
        (None, None) => None,
    }
}

fn passed(can_delete: bool) -> (String, Tone) {
    let words = if can_delete {
        "Connected. The key may delete, so a clip can be deleted there too."
    } else {
        "Connected. The key may not delete; clips are deleted on this PC only."
    };
    (words.to_owned(), Tone::Success)
}

/// What the speed test measured, in one line: the upload rate to the bucket, over as many
/// connections as the uploads use (it never sets the speed limit, which is the
/// user's alone), and when, in local time (`super::speed`, Done).
pub(super) fn measured(found: Option<LineMeasurement>, speed: &Speed) -> String {
    let Some(found) = found else {
        return "Not tested yet. It runs before the first upload.".to_owned();
    };
    let at = found.at.with_offset_minutes(speed.offset_minutes).to_civil();
    let today = speed.local_now.to_civil();
    let day = if (at.year, at.month, at.day) == (today.year, today.month, today.day) {
        "today".to_owned()
    } else {
        let month = MONTHS.get(usize::from(at.month).saturating_sub(1)).unwrap_or(&"");
        format!("{} {month}", at.day)
    };
    format!("{} to your bucket; tested {day} {:02}:{:02}.", mbit(found.upload), at.hour, at.minute)
}

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The line under a running or waiting speed test (`super::speed`, While it runs).
pub(super) fn running(run: &Run) -> String {
    match run {
        Run::Waiting(why) => why.clone(),
        Run::Starting => "Starting the speed test…".to_owned(),
        Run::Uploading { left, rate: Some(rate) } => {
            format!("Testing upload speed… {}, {left} s left", mbit(*rate))
        }
        Run::Uploading { left, rate: None } => format!("Testing upload speed… {left} s left"),
        Run::Reading { left } => format!("Reading a clip back from your bucket… {left} s left"),
    }
}

/// The line speed's hint: where the speed comes from and what busy means, in one read.
pub(super) fn line(typed: bool) -> String {
    let free = 100 - bsp_cloud::settings::NetworkLimits::BUSY_SHARE_PERCENT;
    if typed {
        format!("Uploads run only while {free} % of it is free.")
    } else {
        format!("From the speed test, likely low: type yours. Uploads need {free} % of it free.")
    }
}

/// The upload hours' hint while there are none.
pub(super) const HOURS: &str = "Or only in the hours you set.";

/// What Remove does, said before and after it is set (`super::rules`).
pub(super) const REMOVE_EXPLAINED: &str = "After a checked upload the video is deleted from this \
     PC to free the disk; the bucket's copy is the backup. The clip stays in your library with \
     its picture, title and tags, and plays from the bucket.";
