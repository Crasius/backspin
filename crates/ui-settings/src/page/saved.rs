//! What the page tells of a save that did not reach the file or the recorder: the message under the
//! field the user changed last, and a line in the activity log.

use crate::activity::{ActivityLog, Level};
use crate::logic::fields::{Field, Messages};
use crate::save::Outcome;

/// Tells `outcome` of the save that followed a change of `field`.
pub(super) fn tell(
    outcome: Outcome,
    field: Option<Field>,
    messages: &mut Messages,
    activity: &mut ActivityLog,
) {
    match outcome {
        Outcome::Failed(reason) => {
            if let Some(field) = field {
                messages.save_failed(field, &reason);
            }
            activity.push(Level::Error, format!("The settings could not be saved: {reason}."));
        }
        Outcome::Offline => activity.push(
            Level::Info,
            "Saved. The recorder is not running; it applies the settings when it starts.",
        ),
        Outcome::Unanswered => {
            let reason = "it did not take the change in time.";
            if let Some(field) = field {
                messages.apply_failed(field, reason);
            }
            activity
                .push(Level::Warning, format!("The recorder did not apply the settings: {reason}"));
        }
    }
}
