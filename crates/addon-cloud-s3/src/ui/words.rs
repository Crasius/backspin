//! The page's sentences: the test's outcome and how far the clips from the bucket are. Plain
//! functions of the model, so their words are tested without a context.

use bsp_i18n::t;
use ui_widgets::controls::chips::Tone;

use super::{Model, Restore, Test};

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
