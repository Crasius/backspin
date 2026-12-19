//! The page's one way to the recorder: [`RecorderLink::send`]. The app shell passes its
//! `bsp_ipc::IpcClient` (or `None` while no recorder runs); tests pass a fake that records what
//! was sent. The page sends `ListAudioDevices`, `ListGpus`, `ListDetectedGames` and
//! `ListIntegrations` when it needs the lists and `ReloadSettings` after every save; the answers
//! come back through `SettingsPage::on_notice`.

use bsp_ipc::{Command, IpcClient, IpcError};

pub trait RecorderLink {
    /// Queues `command` for the recorder without waiting.
    fn send(&self, command: &Command) -> Result<(), IpcError>;
}

impl RecorderLink for IpcClient {
    fn send(&self, command: &Command) -> Result<(), IpcError> {
        Self::send(self, command)
    }
}

/// No connection: every send fails as disconnected (the recorder reads the saved file when it
/// starts).
impl<T: RecorderLink> RecorderLink for Option<T> {
    fn send(&self, command: &Command) -> Result<(), IpcError> {
        self.as_ref().map_or(Err(IpcError::Disconnected), |link| link.send(command))
    }
}
