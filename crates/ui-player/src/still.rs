//! A picture the user laid over the clip, on the card that draws the window ([`lay_picture`]).

use bsp_gpu::Still;
use bsp_model::units::FrameSize;
use ui_shell::over::{Over, Picture};

use crate::state::FailReason;

/// Puts the picture of `size` pixels `pixels` (red, green, blue and alpha, rows from the top) on the card, for the
/// page to show. It takes as long as the card does: for a worker.
///
/// # Errors
///
/// There is no card, or it takes no such picture.
pub fn lay_picture([width, height]: [u32; 2], pixels: &[u8]) -> Result<Over, FailReason> {
    let gpu = bsp_decode::process().and_then(|gpu| gpu.device()).map_err(FailReason::Video)?;
    let still = Still::new(&gpu, FrameSize::new(width, height), pixels).map_err(|error| {
        tracing::warn!(%error, "player: a picture over the clip is not on the card");
        FailReason::Unsupported
    })?;
    let over = Over::new();
    over.lay(Picture::Still(gpu, still));
    Ok(over)
}
