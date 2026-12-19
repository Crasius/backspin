//! Stills of a clip for the app: the library's pictures, the editor's first frames, its film strip
//! and the picture of a saved trim. They decode on the GPU like the player (`bsp_decode::stills`);
//! this module adds the stills of a clip the player reads from a [`ClipSource`] that is no file on
//! this PC.

use bsp_decode::stills::filmstrip_from;
pub use bsp_decode::stills::{RgbaImage, StillError, filmstrip, thumbnail};

use crate::decode::ClipSource;

/// [`filmstrip`] of a clip that is no file on this PC (a copy's stream): it opens `source` and
/// reads its keyframes, so it waits on the network.
pub fn filmstrip_of(
    source: ClipSource,
    count: usize,
    height: u32,
) -> Result<Vec<RgbaImage>, StillError> {
    let file = source.open().map_err(StillError::Media)?;
    filmstrip_from(&file, count, height)
}
