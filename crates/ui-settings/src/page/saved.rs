//! What the page tells of a save that did not reach the file or the recorder: the message under the
//! field the user changed last, and a line in the activity log.

use crate::activity::{ActivityLog, Level};
use crate::logic::fields::{Field, Messages};
use crate::save::Outcome;
use bsp_i18n::{kept, text};

/// Tells `outcome` of the save that followed a change of `field`.
pub(super) fn tell(
    outcome: Outcome,
    field: Option<Field>,
    messages: &mut Messages,
    activity: &mut ActivityLog,
) {
    match outcome {
        Outcome::Failed(reason) => {
            activity.push(Level::Error, kept!("save.failed", reason = &reason));
            if let Some(field) = field {
                messages.save_failed(field, reason);
            }
        }
        Outcome::Offline => activity.push(Level::Info, text!("save.offline")),
        Outcome::Unanswered => {
            if let Some(field) = field {
                messages.unanswered(field);
            }
            activity.push(Level::Warning, text!("save.unanswered"));
        }
    }
}
