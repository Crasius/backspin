//! The page's sentences: the status line and the test's outcome. Plain functions of the model,
//! so their words are tested without a context.

use bsp_addon::message::status::Activity;
use bsp_model::units::ByteSize;
use ui_widgets::controls::chips::Tone;

use super::{Found, Model, Test};

/// The status in one line and its tone (`super`, module doc).
pub(super) fn status(model: &Model) -> (String, Tone) {
    let status = &model.status;
    let waiting = match status.waiting {
        0 => String::new(),
        1 => " 1 clip waits.".to_owned(),
        count => format!(" {count} clips wait."),
    };
    match status.activity {
        Activity::Working => {
            let (done, total) =
                status.in_flight.as_ref().map_or((0, 0), |flight| (flight.done, flight.total));
            let percent = done.saturating_mul(100) / total.max(1);
            (format!("Copying a clip, {percent} % done.{waiting}"), Tone::Accent)
        }
        Activity::Paused => (format!("Moves are paused.{waiting}"), Tone::Neutral),
        Activity::Stopped => {
            let why = status
                .last_problem
                .as_ref()
                .map_or("A problem stops the moves.", |problem| problem.message.as_str());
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
    let passed_before = model.place().and_then(|place| place.last_check);
    match (&model.test, passed_before) {
        (Some(Test::Waiting), _) => {
            Some(("Saved. The test runs when no game is running.".to_owned(), Tone::Neutral))
        }
        (Some(Test::Testing), _) => Some(("Testing the folder…".to_owned(), Tone::Accent)),
        (Some(Test::Passed(found)), _) => Some(passed(*found)),
        (Some(Test::Failed(why)), _) => Some((format!("The test failed: {why}"), Tone::Error)),
        (None, Some(check)) => Some(passed(Found { can_delete: check.can_delete, free: None })),
        (None, None) => None,
    }
}

/// A passed test in words: reachable and writable, the free space, the delete right.
fn passed(found: Found) -> (String, Tone) {
    let free = found.free.map_or(String::new(), |free| format!(" {} free.", size(free)));
    let delete = if found.can_delete {
        ""
    } else {
        " Files there cannot be deleted, so clips are deleted on this PC only."
    };
    (format!("Reachable and writable.{free}{delete}"), Tone::Success)
}

/// A size in the largest unit that keeps a number of at least one ("1.8 TB", "640 GB").
pub(super) fn size(bytes: ByteSize) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    #[expect(clippy::cast_precision_loss, reason = "a size for the user's eyes")]
    let mut value = bytes.as_bytes() as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let name = UNITS.get(unit).copied().unwrap_or("TB");
    if unit == 0 || value >= 10.0 {
        format!("{value:.0} {name}")
    } else {
        format!("{value:.1} {name}")
    }
}

/// What Remove does, said before and after it is set.
pub(super) const REMOVE_EXPLAINED: &str = "After a checked copy the video is deleted from this \
     PC to free the disk; the share's copy is the backup. The clip stays in your library with \
     its picture, title and tags, and plays from the share.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passed_test_says_reachable_writable_and_the_free_space() {
        let found = Found { can_delete: true, free: Some(ByteSize::from_bytes(1_830_000_000_000)) };
        assert_eq!(passed(found).0, "Reachable and writable. 1.8 TB free.");
        let held = Found { can_delete: false, free: None };
        assert!(passed(held).0.ends_with("deleted on this PC only."));
        assert_eq!(size(ByteSize::from_bytes(640_000_000_000)), "640 GB");
        assert_eq!(size(ByteSize::from_bytes(12)), "12 bytes");
    }
}
