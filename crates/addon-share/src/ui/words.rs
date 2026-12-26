//! The page's sentences: the status line and the test's outcome. Plain functions of the model,
//! so their words are tested without a context.

use bsp_addon::message::status::Activity;
use bsp_i18n::{decimal, t};
use bsp_model::units::ByteSize;
use ui_widgets::controls::chips::Tone;

use super::{Found, Model, Test};

/// The status in one line and its tone (`super`, module doc).
pub(super) fn status(model: &Model) -> (String, Tone) {
    let status = &model.status;
    let waiting = status.waiting;
    match status.activity {
        Activity::Working => {
            let (done, total) =
                status.in_flight.as_ref().map_or((0, 0), |flight| (flight.done, flight.total));
            let percent = done.saturating_mul(100) / total.max(1);
            (t!("status.working", percent, waiting), Tone::Accent)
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
            let why = status.waits_for.as_deref().unwrap_or(t!("waits.no_place"));
            (why.to_owned(), Tone::Neutral)
        }
    }
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
pub(super) fn test(model: &Model) -> Option<(String, Tone)> {
    let passed_before = model.place().and_then(|place| place.last_check);
    match (&model.test, passed_before) {
        (Some(Test::Waiting), _) => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        (Some(Test::Testing), _) => Some((t!("test.testing").to_owned(), Tone::Accent)),
        (Some(Test::Passed(found)), _) => Some(passed(*found)),
        (Some(Test::Failed(why)), _) => Some((t!("test.failed", why), Tone::Error)),
        (None, Some(check)) => Some(passed(Found { can_delete: check.can_delete, free: None })),
        (None, None) => None,
    }
}

/// A passed test in words: reachable and writable, the free space, the delete right.
fn passed(found: Found) -> (String, Tone) {
    let line = match (found.free.map(size), found.can_delete) {
        (None, true) => t!("test.passed").to_owned(),
        (None, false) => t!("test.passed_no_delete").to_owned(),
        (Some(free), true) => t!("test.passed_free", free),
        (Some(free), false) => t!("test.passed_free_no_delete", free),
    };
    (line, Tone::Success)
}

/// A size in the largest unit that keeps a number of at least one ("1.8 TB", "640 GB").
pub(super) fn size(bytes: ByteSize) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes.as_bytes() < 1000 {
        return t!("size.bytes", count = bytes.as_bytes());
    }
    #[expect(clippy::cast_precision_loss, reason = "a size for the user's eyes")]
    let mut value = bytes.as_bytes() as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let name = UNITS.get(unit).copied().unwrap_or("TB");
    format!("{} {name}", decimal(value, usize::from(value < 10.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passed_test_says_what_cannot_be_deleted_and_sizes_read_plainly() {
        let held = Found { can_delete: false, free: None };
        assert!(passed(held).0.ends_with("deleted on this PC only."));
        assert_eq!(size(ByteSize::from_bytes(640_000_000_000)), "640 GB");
        assert_eq!(size(ByteSize::from_bytes(12)), "12 bytes");
    }
}
