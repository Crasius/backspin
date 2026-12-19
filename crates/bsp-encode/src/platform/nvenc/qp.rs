//! Sharper regions as NVENC's QP delta map: the block side and the delta of each
//! strength step that `crate::regions` rasterises with.
//!
//! - **The map kind.** \[docs: `nvEncodeAPI.h` 13.1, `NV_ENC_QP_MAP_MODE` and
//!   `NV_ENC_PIC_PARAMS::qpDeltaMap`\] `NV_ENC_QP_MAP_DELTA` takes one signed byte per macroblock
//!   (H.264), per coding tree block (HEVC) and per superblock (AV1) in raster order, "applied on
//!   top of the QP chosen by rate control". The other kind, the emphasis map, "is only supported
//!   for H264 codec currently" and not together with adaptive quantization, so it is not used.
//! - **Blocks** ([`block_side`]). The header names the unit, not its size in pixels. \[measured
//!   on an RTX 5090, driver 32.0.16.2101, by the GPU test of the regions\] 16 for H.264,
//!   32 for HEVC and 64 for AV1 are the sizes at which NVENC takes the map and the marked blocks
//!   are the ones that get sharper.
//! - **Steps** ([`delta`]). Our own numbers, chosen from the measured effect per codec
//!   (the GPU test of the regions): a negative delta is a finer quantizer. With a bitrate
//!   target the rate control pays for it everywhere else, so the file keeps its size; with
//!   constant quality nothing pays, and the file grows by what the regions cost.

use bsp_model::clip::VideoCodec;
use bsp_model::settings::{SharpRegions, Sharpness};
use bsp_model::units::FrameSize;

use crate::regions::{MarkedRegion, RegionMap, marked};

/// The side in pixels of the block one map byte stands for (module doc, Blocks).
pub(super) const fn block_side(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::H264 => 16,
        VideoCodec::Hevc => 32,
        VideoCodec::Av1 => 64,
    }
}

/// The QP delta of a strength step (module doc, Steps). H.264 and HEVC count in QP, where six
/// steps halve the quantizer; AV1 counts in its quantizer index of 0 to 255.
pub const fn delta(codec: VideoCodec, strength: Sharpness) -> i8 {
    match (codec, strength) {
        (VideoCodec::H264 | VideoCodec::Hevc, Sharpness::Low) => -3,
        (VideoCodec::H264 | VideoCodec::Hevc, Sharpness::Medium) => -6,
        (VideoCodec::H264 | VideoCodec::Hevc, Sharpness::High) => -10,
        (VideoCodec::Av1, Sharpness::Low) => -12,
        (VideoCodec::Av1, Sharpness::Medium) => -24,
        (VideoCodec::Av1, Sharpness::High) => -40,
    }
}

/// A map of zeros in `codec`'s blocks for frames of `size`.
pub(super) fn map(codec: VideoCodec, size: FrameSize) -> RegionMap {
    RegionMap::new(block_side(codec), size)
}

/// The user's regions with the deltas of their strength steps for `codec`.
pub(super) fn deltas(
    codec: VideoCodec,
    regions: &SharpRegions,
) -> impl Iterator<Item = MarkedRegion> {
    marked(regions, move |strength| delta(codec, strength))
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::SharpRegion;

    use super::*;

    #[test]
    fn the_map_has_a_byte_per_block_of_the_codec() {
        let size = FrameSize::new(2560, 1440);
        let lens = [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1]
            .map(|codec| (map(codec, size).columns(), map(codec, size).values().len()));
        // 1440 rows are 90 macroblocks, 45 coding tree blocks and 22.5 superblocks.
        assert_eq!(lens, [(160, 14_400), (80, 3_600), (40, 920)]);
    }

    #[test]
    fn the_owners_steps_become_finer_quantizers_in_the_codecs_own_units() {
        let list = SharpRegions::from_slice(&[
            SharpRegion { strength: Sharpness::Low, ..SharpRegion::CENTRE },
            SharpRegion { strength: Sharpness::High, ..SharpRegion::CENTRE },
        ]);
        let of = |codec| deltas(codec, &list).map(|r| r.value).collect::<Vec<_>>();
        assert_eq!(of(VideoCodec::H264), [-3, -10]);
        assert_eq!(of(VideoCodec::Hevc), [-3, -10]);
        assert_eq!(of(VideoCodec::Av1), [-12, -40]);
        for codec in [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1] {
            let steps = Sharpness::ALL.map(|step| delta(codec, step));
            assert!(steps.is_sorted_by(|a, b| a > b), "{codec:?}: each step is stronger");
        }
    }
}
