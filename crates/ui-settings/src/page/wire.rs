//! What the page owes the recorder, and whether the recorder answers.

use bsp_ipc::Command;

/// The page's side of the recorder's link.
pub(super) struct Wire {
    /// The recorder's lists are to be asked for (at the start and after it reconnected).
    pub(super) lists_wanted: bool,
    /// Commands the pages queued (Add a game's program file, the keyboards with analog keys).
    pub(super) outbox: Vec<Command>,
    /// Whether the recorder answered since the link last dropped.
    pub(super) is_online: bool,
}
