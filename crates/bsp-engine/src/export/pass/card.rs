//! The graphics card in the hands of one try of an export.
//!
//! - **One export at a time on a card**, across all processes ([`Card::take`]). Two at once share one
//!   encoder and one decoder: each takes twice as long and holds its pictures all the while. The next
//!   one waits in the card's line before it opens anything there. Playing, recording and moving
//!   clips never ask.
//! - **One device** for the decoder, the pass that makes the new pictures and the encoder, so a
//!   picture stays where it is. It is opened with the process's GPU class below the normal one
//!   (`bsp_gpu::GpuDevice::new`): a game's frames go first.
//! - **Given back** with everything on it when the try is over (`crate::export::control`).

use std::sync::Arc;

use bsp_gpu::{Adapter, AdapterChoice, GpuDevice};
use bsp_model::settings::GpuChoice;

use crate::export::ExportError;
use crate::export::control::Turn;
use crate::export::platform::Line;

/// The line of the card with this LUID.
pub(crate) fn line_of(luid: u64) -> String {
    format!("Local\\BackspinExport-{luid:016x}")
}

/// The card and its device (module doc). Whatever was opened on the device goes before it.
pub(crate) struct Card {
    device: Arc<GpuDevice>,
    /// The next export's turn comes when this one's device is closed.
    _line: Option<Line>,
}

impl Card {
    /// The settings' card `adapter`, else the high-performance one, once no other export is on it.
    pub(crate) fn take(adapter: Option<&GpuChoice>, turn: &Turn<'_>) -> Result<Self, ExportError> {
        let luid = Adapter::find(AdapterChoice::of_setting(adapter))?.info().luid;
        let line = match turn.wait(|ended| Line::take(&line_of(luid), ended)) {
            Ok(line) => Some(line),
            // A line nobody may join (another user's right on it) costs time and no video.
            Err(ExportError::Wait(error)) => {
                tracing::warn!(%error, "export: not in the card's line");
                None
            }
            Err(error) => return Err(error),
        };
        let device = Arc::new(GpuDevice::new(AdapterChoice::Luid(luid))?);
        Ok(Self { device, _line: line })
    }

    pub(crate) const fn device(&self) -> &Arc<GpuDevice> {
        &self.device
    }

    /// `error`, or the loss of the card when that is what made the call fail.
    pub(crate) fn cause(&self, error: ExportError) -> ExportError {
        match self.device.removal() {
            Some(removal) if !matches!(error, ExportError::Cancelled) => {
                ExportError::CardLost(format!("{removal:?}: {error}"))
            }
            _ => error,
        }
    }
}
