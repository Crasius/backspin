//! The session's 4:4:4 decision (the encoder module's doc, 4:4:4).

use bsp_model::clip::VideoCodec;
use bsp_model::control::{EncodeSupport, PlaybackSupport};
use bsp_model::stats::FullChromaBlock;

/// The GPU a session runs on, as far as the 4:4:4 decision reads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChromaGpu<'a> {
    pub(crate) name: &'a str,
    pub(crate) driver: u64,
    /// Whether the device writes the AYUV picture (`bsp_gpu::GpuDevice::writes_full_chroma`).
    pub(crate) converts: bool,
}

/// Why a session of `codec` on `gpu`, whose encoder takes `encode`, records 4:2:0 although the
/// settings ask for 4:4:4 (`wanted`), given the player's answers `playback`; `None` when it
/// records what the settings ask for.
pub(super) fn block(
    wanted: bool,
    codec: VideoCodec,
    gpu: ChromaGpu<'_>,
    playback: &[PlaybackSupport],
    encode: EncodeSupport,
) -> Option<FullChromaBlock> {
    let answered = playback.iter().any(|answer| answer.is_about(gpu.name, gpu.driver));
    let offered = PlaybackSupport::offered(playback, gpu.name, gpu.driver, encode);
    let block = if !wanted {
        None
    } else if encode.full_chroma.has(codec) && !answered {
        Some(FullChromaBlock::PlaybackUnknown)
    } else if !offered.has(codec) {
        Some(FullChromaBlock::Codec(codec))
    } else if !gpu.converts {
        Some(FullChromaBlock::Conversion)
    } else {
        None
    };
    if let Some(block) = block {
        tracing::warn!("the settings ask for 4:4:4; the session records 4:2:0: {block:?}");
    }
    block
}
