//! What the page owes the recorder, and whether the recorder answers.

use bsp_ipc::{Command, IpcError};

use super::SettingsPage;
use crate::link::RecorderLink;

/// The page's side of the recorder's link.
pub(super) struct Wire {
    /// The recorder's lists are to be asked for (at the start and after it reconnected).
    pub(super) lists_wanted: bool,
    /// Commands the pages queued (Add a game's program file, the keyboards with analog keys).
    pub(super) outbox: Vec<Command>,
    /// Whether the recorder answered since the link last dropped.
    pub(super) is_online: bool,
}

/// Sends what the pages queued; a program file the recorder did not get fails its dialog.
pub(super) fn send_queued(page: &mut SettingsPage, link: &dyn RecorderLink) {
    for command in std::mem::take(&mut page.wire.outbox) {
        let Err(error) = link.send(&command) else {
            continue;
        };
        if matches!(error, IpcError::Disconnected) {
            page.wire.is_online = false;
        }
        if matches!(command, Command::AddGame { .. }) {
            page.view.add.failed(crate::ui::games::add::NOT_SENT);
        }
    }
}
