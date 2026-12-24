//! Sharper regions as AMF's importance map: the block side and the importance
//! of each strength step that `crate::regions` rasterises with.
//!
//! - **The map kind.** \[docs: `VideoEncoderVCE.h`, `VideoEncoderHEVC.h`, `VideoEncoderAV1.h`,
//!   `ROI_DATA`\] a per-submission `AMF_SURFACE_GRAY32` surface in host memory ("the ROI map can
//!   only use system memory") with one unsigned 32-bit importance of 0 to 10 per block: per
//!   16 x 16 macroblock for H.264, per 64 x 64 block for HEVC and AV1. AMF has no input of a
//!   signed QP delta per block, so this is the one region input.
//! - **Blocks** ([`block_side`]): the headers' sizes.
//! - **Steps** ([`importance`]): 3, 6 and 10 for the three strengths, our own numbers on AMF's
//!   scale; zero is no region. What they buy is measured by the GPU test of the regions
//!   (`tests/amf/regions.rs`).

use bsp_model::clip::VideoCodec;
use bsp_model::settings::{SharpRegions, Sharpness};
use bsp_model::units::FrameSize;

use crate::regions::{MarkedRegion, RegionMap, marked};

/// The side in pixels of the block one map entry stands for (module doc, Blocks).
pub(super) const fn block_side(codec: VideoCodec) -> u32 {
    match codec {
        VideoCodec::H264 => 16,
        VideoCodec::Hevc | VideoCodec::Av1 => 64,
    }
}

/// The importance of a strength step (module doc, Steps).
pub(super) const fn importance(strength: Sharpness) -> i8 {
    match strength {
        Sharpness::Low => 3,
        Sharpness::Medium => 6,
        Sharpness::High => 10,
    }
}

/// A map of zeros in `codec`'s blocks for frames of `size`.
pub(super) fn map(codec: VideoCodec, size: FrameSize) -> RegionMap {
    RegionMap::new(block_side(codec), size)
}

/// The user's regions with the importance of their strength steps.
pub(super) fn importances(regions: &SharpRegions) -> impl Iterator<Item = MarkedRegion> {
    marked(regions, importance)
}

/// Whether `map` marks a block: the frames of a session carry a map only once one does
/// (`super::encoder`, Regions).
pub(super) fn marks(map: &RegionMap) -> bool {
    map.values().iter().any(|&value| value != 0)
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::SharpRegion;

    use super::*;

    /// Regression: every frame carried a map of zeros, and an RX 9000 refused every frame.
    #[test]
    fn a_session_without_regions_marks_nothing_and_a_region_does() {
        let mut map = map(VideoCodec::Hevc, FrameSize::new(2560, 1440));
        map.fill(importances(&SharpRegions::NONE));
        assert!(!marks(&map));
        let strength = Sharpness::Low;
        let region = SharpRegion { strength, ..SharpRegion::CENTRE };
        map.fill(importances(&SharpRegions::from_slice(&[region])));
        assert!(marks(&map));
    }

    #[test]
    fn the_map_has_an_entry_per_block_of_the_codec() {
        let size = FrameSize::new(2560, 1440);
        let lens = [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1]
            .map(|codec| (map(codec, size).columns(), map(codec, size).values().len()));
        // 1440 rows are 90 macroblocks and 22.5 blocks of 64.
        assert_eq!(lens, [(160, 14_400), (40, 920), (40, 920)]);
    }

    #[test]
    fn each_step_is_more_important_and_inside_amfs_scale() {
        let steps = Sharpness::ALL.map(importance);
        assert!(steps.is_sorted_by(|a, b| a < b), "{steps:?}");
        assert!(steps.iter().all(|step| (1..=10).contains(step)), "{steps:?}");
        let list = SharpRegions::from_slice(&[
            SharpRegion { strength: Sharpness::Low, ..SharpRegion::CENTRE },
            SharpRegion { strength: Sharpness::High, ..SharpRegion::CENTRE },
        ]);
        assert_eq!(importances(&list).map(|r| r.value).collect::<Vec<_>>(), [3, 10]);
    }
}
