//! Sharper regions: the parts of the picture the user marks to get more of the bitrate,
//! the crosshair and the HUD around it before all.
//!
//! - **Relative.** A region is a rectangle in [`REGION_UNIT`]ths of the frame's width and height,
//!   so it stays where it is when the resolution changes; [`SharpRegion::pixels`] places it on a
//!   frame.
//! - **Strength.** Three steps ([`Sharpness`]). What a step does to the encoder is the encoder's
//!   (`bsp_encode`'s QP map); the model only names the step.
//! - **Bounds, our own.** At most [`MAX_SHARP_REGIONS`] regions, each at least
//!   [`MIN_REGION_SIDE`] wide and high. Four covers a crosshair, a minimap, a kill feed and one
//!   more; a board with more rectangles is harder to read than it is useful. The list is a `Copy`
//!   value of that fixed size, so the recording settings stay `Copy`.
//! - **In the file.** A list of regions, `[{"x":3500,"y":3500,"width":3000,"height":3000,
//!   "strength":"medium"}]`; regions past the bound are dropped and every value is clamped
//!   ([`SharpRegions::normalized`]). No region is the default: the picture is encoded as before.

use bsp_i18n::t;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::units::FrameSize;

/// The most regions a game has (module doc, Bounds).
pub const MAX_SHARP_REGIONS: usize = 4;
/// The frame's width and its height in a region's units.
pub const REGION_UNIT: u16 = 10_000;
/// The least width and height of a region: 2 % of the frame's side.
pub const MIN_REGION_SIDE: u16 = 200;

/// How much more of the bitrate a region gets.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Sharpness {
    Low,
    #[default]
    Medium,
    High,
}

impl Sharpness {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => t!("region.low"),
            Self::Medium => t!("region.medium"),
            Self::High => t!("region.high"),
        }
    }
}

/// One region: its top left corner and its size in [`REGION_UNIT`]ths of the frame (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SharpRegion {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    #[serde(default)]
    pub strength: Sharpness,
}

impl SharpRegion {
    /// The "Centre" preset: the middle 30 % of both sides, where a shooter's crosshair and the
    /// fight around it are.
    pub const CENTRE: Self =
        Self { x: 3_500, y: 3_500, width: 3_000, height: 3_000, strength: Sharpness::Medium };

    const EMPTY: Self = Self { x: 0, y: 0, width: 0, height: 0, strength: Sharpness::Medium };

    /// The region inside the frame: its size within [`MIN_REGION_SIDE`] and the whole side, its
    /// corner moved so that all of it lies in the frame.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        self.width = self.width.clamp(MIN_REGION_SIDE, REGION_UNIT);
        self.height = self.height.clamp(MIN_REGION_SIDE, REGION_UNIT);
        self.x = self.x.min(REGION_UNIT - self.width);
        self.y = self.y.min(REGION_UNIT - self.height);
        self
    }

    /// The region on a frame of `size`, in pixels: left, top, right and bottom, the last two
    /// exclusive, rounded to the nearest pixel.
    pub fn pixels(self, size: FrameSize) -> [u32; 4] {
        let at = |units: u16, side: u32| {
            let scaled = u64::from(units) * u64::from(side) + u64::from(REGION_UNIT / 2);
            u32::try_from(scaled / u64::from(REGION_UNIT)).unwrap_or(side).min(side)
        };
        [
            at(self.x, size.width),
            at(self.y, size.height),
            at(self.x.saturating_add(self.width), size.width),
            at(self.y.saturating_add(self.height), size.height),
        ]
    }
}

/// A game's regions, at most [`MAX_SHARP_REGIONS`] (module doc).
#[derive(Clone, Copy, Debug)]
pub struct SharpRegions {
    len: u8,
    regions: [SharpRegion; MAX_SHARP_REGIONS],
}

impl SharpRegions {
    /// No region: the picture is encoded as without the setting.
    pub const NONE: Self = Self { len: 0, regions: [SharpRegion::EMPTY; MAX_SHARP_REGIONS] };

    /// The first [`MAX_SHARP_REGIONS`] of `regions`, each clamped into the frame.
    pub fn from_slice(regions: &[SharpRegion]) -> Self {
        let mut list = Self::NONE;
        for &region in regions {
            list.push(region);
        }
        list
    }

    pub fn as_slice(&self) -> &[SharpRegion] {
        self.regions.get(..usize::from(self.len)).unwrap_or(&self.regions)
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub const fn is_full(&self) -> bool {
        self.len as usize == MAX_SHARP_REGIONS
    }

    pub fn get(&self, index: usize) -> Option<SharpRegion> {
        self.as_slice().get(index).copied()
    }

    /// Adds `region`, clamped into the frame, and returns its index; `None` when the list is
    /// full.
    pub fn push(&mut self, region: SharpRegion) -> Option<usize> {
        let index = self.len();
        *self.regions.get_mut(index)? = region.normalized();
        self.len += 1;
        Some(index)
    }

    /// Replaces the region at `index` with `region`, clamped into the frame; `false` when there
    /// is none.
    pub fn set(&mut self, index: usize, region: SharpRegion) -> bool {
        if index >= self.len() {
            return false;
        }
        self.regions.get_mut(index).is_some_and(|slot| {
            *slot = region.normalized();
            true
        })
    }

    /// Takes the region at `index` out; the ones after it move up.
    pub fn remove(&mut self, index: usize) -> Option<SharpRegion> {
        let removed = self.get(index)?;
        let len = self.len();
        self.regions.copy_within(index + 1..len, index);
        if let Some(last) = self.regions.get_mut(len - 1) {
            *last = SharpRegion::EMPTY;
        }
        self.len -= 1;
        Some(removed)
    }

    pub fn clear(&mut self) {
        *self = Self::NONE;
    }

    /// Every region clamped into the frame.
    #[must_use]
    pub fn normalized(self) -> Self {
        Self::from_slice(self.as_slice())
    }

    /// "Off", "1 region", "3 regions": the value in a settings row.
    pub fn summary(&self) -> String {
        match self.len() {
            0 => t!("region.off").to_owned(),
            count => t!("region.count", count),
        }
    }
}

impl Default for SharpRegions {
    fn default() -> Self {
        Self::NONE
    }
}

impl PartialEq for SharpRegions {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for SharpRegions {}

impl Serialize for SharpRegions {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SharpRegions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<SharpRegion>::deserialize(deserializer).map(|regions| Self::from_slice(&regions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(x: u16, y: u16, width: u16, height: u16) -> SharpRegion {
        SharpRegion { x, y, width, height, strength: Sharpness::High }
    }

    #[test]
    fn a_region_is_clamped_into_the_frame_and_to_the_least_size() {
        assert_eq!(region(9_900, 0, 5_000, 10).normalized(), region(5_000, 0, 5_000, 200));
        assert_eq!(region(0, 9_999, 20_000, 300).normalized(), region(0, 9_700, 10_000, 300));
        assert_eq!(SharpRegion::CENTRE.normalized(), SharpRegion::CENTRE);
    }

    #[test]
    fn a_region_keeps_its_place_at_every_resolution() {
        let centre = SharpRegion::CENTRE;
        assert_eq!(centre.pixels(FrameSize::new(2560, 1440)), [896, 504, 1664, 936]);
        assert_eq!(centre.pixels(FrameSize::new(1920, 1080)), [672, 378, 1248, 702]);
        let whole = region(0, 0, REGION_UNIT, REGION_UNIT);
        assert_eq!(whole.pixels(FrameSize::new(1919, 1079)), [0, 0, 1919, 1079]);
    }

    #[test]
    fn the_list_holds_four_regions_and_removes_in_place() {
        let mut list = SharpRegions::NONE;
        assert_eq!((list.summary().as_str(), list.is_empty()), ("Off", true));
        for i in 0..4_u16 {
            assert_eq!(list.push(region(i * 1_000, 0, 500, 500)), Some(usize::from(i)));
        }
        assert!(list.is_full());
        assert_eq!(list.push(SharpRegion::CENTRE), None, "our own bound");
        assert_eq!(list.remove(1), Some(region(1_000, 0, 500, 500)));
        assert_eq!(list.remove(7), None);
        let left: Vec<u16> = list.as_slice().iter().map(|r| r.x).collect();
        assert_eq!((left, list.summary().as_str()), (vec![0, 2_000, 3_000], "3 regions"));
        assert!(list.set(0, region(9_999, 0, 500, 500)));
        assert_eq!(list.get(0), Some(region(9_500, 0, 500, 500)));
        assert!(!list.set(3, SharpRegion::CENTRE));
        // A list that had more regions equals one that never had them.
        let mut again = SharpRegions::from_slice(list.as_slice());
        assert_eq!(again, list);
        again.clear();
        assert_eq!(again, SharpRegions::default());
    }

    #[test]
    fn the_file_holds_a_list_and_a_longer_or_odd_one_loads_clamped() {
        let list = SharpRegions::from_slice(&[SharpRegion::CENTRE]);
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(json, r#"[{"x":3500,"y":3500,"width":3000,"height":3000,"strength":"medium"}]"#);
        assert_eq!(serde_json::from_str::<SharpRegions>(&json).unwrap(), list);
        let odd = r#"[{"x":9990,"y":0,"width":1,"height":1},{"x":0,"y":0,"width":500,"height":500,
            "strength":"low"},{"x":1,"y":1,"width":500,"height":500},{"x":2,"y":2,"width":500,
            "height":500},{"x":3,"y":3,"width":500,"height":500}]"#;
        let loaded: SharpRegions = serde_json::from_str(odd).unwrap();
        assert_eq!(loaded.len(), MAX_SHARP_REGIONS);
        assert_eq!(
            loaded.get(0),
            Some(SharpRegion { x: 9_800, y: 0, width: 200, height: 200, ..SharpRegion::CENTRE })
        );
        assert_eq!(loaded.get(1).map(|r| r.strength), Some(Sharpness::Low));
    }
}
