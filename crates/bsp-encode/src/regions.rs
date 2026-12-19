//! Sharper regions as a map of blocks: the pure part every backend with a
//! region input shares, from the user's regions to one value per block that goes with a frame.
//! The backend gives the block side and the value of each strength step: NVENC a signed QP delta
//! per macroblock, coding tree block or superblock (`platform::nvenc::qp`), AMF an importance per
//! 16 or 64 pixels.
//!
//! - **A region's blocks.** Every block a region touches, so the region is sharp to its edge;
//!   the map is at most one block wider than the region on each side.
//! - **Overlaps.** Where regions overlap, the stronger step counts: the value further from zero.
//!   A value of zero is no region.
//! - **Steady state.** A map is made once per session at its frame size; [`RegionMap::fill`]
//!   rewrites it in place and allocates nothing.

use bsp_model::settings::{SharpRegion, SharpRegions, Sharpness};
use bsp_model::units::FrameSize;

/// A rectangle of the frame and the value its blocks get.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkedRegion {
    /// Only the rectangle counts; the strength is `value`.
    pub region: SharpRegion,
    pub value: i8,
}

/// The user's regions with the value `step` gives each one's strength.
pub fn marked(
    regions: &SharpRegions,
    step: impl Fn(Sharpness) -> i8,
) -> impl Iterator<Item = MarkedRegion> {
    regions
        .as_slice()
        .iter()
        .map(move |&region| MarkedRegion { region, value: step(region.strength) })
}

/// The map of one frame size: a value per block, rows of [`RegionMap::columns`] (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegionMap {
    block: u32,
    columns: u32,
    size: FrameSize,
    values: Vec<i8>,
}

impl RegionMap {
    /// A map of zeros for frames of `size` in blocks of `block` pixels a side: the picture as the
    /// rate control alone encodes it.
    pub fn new(block: u32, size: FrameSize) -> Self {
        let block = block.max(1);
        let (columns, rows) = (size.width.div_ceil(block), size.height.div_ceil(block));
        let len = usize::try_from(u64::from(columns) * u64::from(rows)).unwrap_or(0);
        Self { block, columns, size, values: vec![0; len] }
    }

    /// Writes `regions` over the map, which forgets what it held (module doc). Nothing is
    /// allocated.
    pub fn fill(&mut self, regions: impl Iterator<Item = MarkedRegion>) {
        self.values.fill(0);
        let columns = usize::try_from(self.columns).unwrap_or(0);
        if columns == 0 {
            return;
        }
        for MarkedRegion { region, value } in regions {
            let [left, top, right, bottom] = region.pixels(self.size);
            if value == 0 || left >= right || top >= bottom {
                continue;
            }
            let span = |from: u32, to: u32| {
                let first = usize::try_from(from / self.block).unwrap_or(0);
                first..usize::try_from(to.div_ceil(self.block)).unwrap_or(0)
            };
            let (across, down) = (span(left, right), span(top, bottom));
            for row in self.values.chunks_exact_mut(columns).take(down.end).skip(down.start) {
                for cell in row.get_mut(across.clone()).unwrap_or(&mut []) {
                    // The stronger step: the value further from zero.
                    if value.unsigned_abs() > cell.unsigned_abs() {
                        *cell = value;
                    }
                }
            }
        }
    }

    pub const fn columns(&self) -> u32 {
        self.columns
    }

    pub fn values(&self) -> &[i8] {
        &self.values
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::REGION_UNIT;

    use super::*;

    fn region(x: u16, y: u16, width: u16, height: u16) -> SharpRegion {
        SharpRegion { x, y, width, height, strength: Sharpness::Medium }
    }

    fn rows(map: &RegionMap) -> Vec<Vec<i8>> {
        map.values().chunks(map.columns() as usize).map(<[i8]>::to_vec).collect()
    }

    #[test]
    fn the_map_has_a_value_per_block_with_the_last_ones_cut_by_the_frame() {
        let size = FrameSize::new(2560, 1440);
        let lens = [16, 32, 64].map(|block| {
            let map = RegionMap::new(block, size);
            (map.columns(), map.values().len())
        });
        // 1440 rows are 90 blocks of 16, 45 of 32 and 22.5 of 64.
        assert_eq!(lens, [(160, 14_400), (80, 3_600), (40, 920)]);
        let odd = RegionMap::new(16, FrameSize::new(1918, 1078));
        assert_eq!((odd.columns(), odd.values().len()), (120, 120 * 68));
        assert!(odd.values().iter().all(|&v| v == 0));
    }

    #[test]
    fn a_region_marks_every_block_it_touches_and_the_stronger_step_wins_an_overlap() {
        // 8 x 4 blocks of 16 pixels.
        let mut map = RegionMap::new(16, FrameSize::new(128, 64));
        // Pixels 40..72 across and 16..40 down: blocks 2..5 and 1..3.
        let inner = MarkedRegion { region: region(3_125, 2_500, 2_500, 3_750), value: -6 };
        // The right half, all rows of the lower half.
        let right = MarkedRegion { region: region(5_000, 5_000, 5_000, 5_000), value: -10 };
        map.fill([inner, right].into_iter());
        assert_eq!(
            rows(&map),
            [
                vec![0, 0, 0, 0, 0, 0, 0, 0],
                vec![0, 0, -6, -6, -6, 0, 0, 0],
                vec![0, 0, -6, -6, -10, -10, -10, -10],
                vec![0, 0, 0, 0, -10, -10, -10, -10],
            ]
        );
        // Positive values (an importance) compare the same way.
        map.fill(
            [MarkedRegion { value: 6, ..inner }, MarkedRegion { value: 3, ..right }].into_iter(),
        );
        assert_eq!(rows(&map)[2], [0, 0, 6, 6, 6, 3, 3, 3]);
        // A new fill forgets the old regions; no region is a map of zeros.
        map.fill(std::iter::empty());
        assert!(map.values().iter().all(|&v| v == 0));
    }

    #[test]
    fn the_whole_frame_and_the_smallest_region_both_fit_the_map() {
        let mut map = RegionMap::new(64, FrameSize::new(2560, 1440));
        let whole = region(0, 0, REGION_UNIT, REGION_UNIT);
        map.fill([MarkedRegion { region: whole, value: -24 }].into_iter());
        assert!(map.values().iter().all(|&v| v == -24), "the cut last row too");
        let corner = region(9_800, 9_800, 200, 200);
        map.fill([MarkedRegion { region: corner, value: -12 }].into_iter());
        let marked: Vec<usize> =
            map.values().iter().enumerate().filter(|(_, v)| **v != 0).map(|(i, _)| i).collect();
        assert_eq!(marked, [22 * 40 + 39], "the last block of the cut last row");
    }

    #[test]
    fn each_region_gets_the_value_of_its_strength_step() {
        let list = SharpRegions::from_slice(&[
            SharpRegion { strength: Sharpness::Low, ..SharpRegion::CENTRE },
            SharpRegion { strength: Sharpness::High, ..SharpRegion::CENTRE },
        ]);
        let step = |strength| match strength {
            Sharpness::Low => 3,
            Sharpness::Medium => 6,
            Sharpness::High => 10,
        };
        let values: Vec<i8> = marked(&list, step).map(|r| r.value).collect();
        assert_eq!(values, [3, 10]);
    }
}
