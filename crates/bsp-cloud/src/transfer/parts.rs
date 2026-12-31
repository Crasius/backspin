//! How a file is cut into parts (`docs/architecture.md`, Cloud, The upload).
//!
//! A file within one part is one `PutObject`. A larger one is a multipart upload with parts of
//! [`PART_SIZE`], or larger when the file would need more than [`MAX_PARTS`] parts; every part
//! but the last has the same size, which R2 requires \[docs: Multipart upload\].
//! A larger part size is a whole number of mebibytes.
//!
//! # The cut of an object that is there
//! The `ETag` of a multipart upload is made of the MD5s of its parts, so it can only be held against
//! the cut it went up in, and another build may have cut the same file smaller. The `ETag` ends with
//! the count of parts, and [`PartPlan::of_object`] takes the whole number of mebibytes that gives as
//! many: only one does, but for a file of so few parts that every build cuts it into the smallest.
//!
//! # What a later build may choose
//! The record of a copy does not name the cut, and another PC that finds the clip at the storage knows
//! nothing but the `ETag` and the length. So builds from 0.8.0 on bring back, and prove, what is cut as
//! [`PartPlan::of_object`] finds it: for each count of parts that a file can have there is one such cut, the
//! smallest whole number of mebibytes that gives that many, or [`PART_SIZE`] where that does. Any other cut
//! is refused by them where the target keeps no checksum of the whole. Playing asks for no cut at all.
//!
//! The limits are the targets' own \[docs\]: parts 1 to 10,000 and 5 MiB to
//! 5 GiB each. Nothing here enforces the 5 GiB: a file that would need a larger part is
//! above 48 TiB, and the target says so itself.

use bsp_model::units::ByteSize;

use crate::target::ByteRange;
use crate::verify::count_of_parts;

/// The size of every part but the last: 16 MiB (our own).
pub const PART_SIZE: u64 = 16 << 20;
/// The smallest part but the last that a target takes \[docs: Amazon S3 and R2\].
const SMALLEST: u64 = 5 << 20;
/// Parts a multipart upload has at most \[docs: Amazon S3 and R2\].
pub const MAX_PARTS: u64 = 10_000;
const MIB: u64 = 1 << 20;

/// The cut of one file (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartPlan {
    size: u64,
    part_size: u64,
}

impl PartPlan {
    /// The cut of a file of `size`, as the product cuts it.
    pub fn for_size(size: ByteSize) -> Self {
        Self::cut(size, PART_SIZE)
    }

    /// The cut of a file of `size` into parts of at least `least_part` bytes.
    pub fn cut(size: ByteSize, least_part: u64) -> Self {
        let size = size.as_bytes();
        let least_part = least_part.max(1);
        if size.div_ceil(least_part) <= MAX_PARTS {
            return Self { size, part_size: least_part };
        }
        let needed = size.div_ceil(MAX_PARTS).div_ceil(MIB).saturating_mul(MIB);
        Self { size, part_size: needed.max(least_part) }
    }

    /// The cut in which an object of `size` with this `etag` went up (module doc): the one into parts of
    /// at least `least_part`, unless the count of its parts is another one's.
    pub fn of_object(size: ByteSize, least_part: u64, etag: &str) -> Self {
        let usual = Self::cut(size, least_part);
        let Some(parts) = count_of_parts(etag).filter(|parts| *parts != usual.count()) else {
            return usual;
        };
        let each = size.as_bytes().div_ceil(u64::from(parts)).next_multiple_of(MIB);
        let other = Self { size: size.as_bytes(), part_size: each.max(SMALLEST) };
        if other.count() == parts { other } else { usual }
    }

    /// The cut a journal recorded; `None` when its part size cannot cut the file.
    pub fn with_part_size(size: ByteSize, part_size: u64) -> Option<Self> {
        let plan = Self { size: size.as_bytes(), part_size };
        (part_size > 0 && u64::from(plan.count()) <= MAX_PARTS).then_some(plan)
    }

    pub const fn size(&self) -> ByteSize {
        ByteSize::from_bytes(self.size)
    }

    pub const fn part_size(&self) -> ByteSize {
        ByteSize::from_bytes(self.part_size)
    }

    /// Whether the file goes up as one `PutObject`.
    pub const fn is_single(&self) -> bool {
        self.size <= self.part_size
    }

    /// The number of parts; an empty file has one empty part.
    pub fn count(&self) -> u32 {
        u32::try_from(self.size.div_ceil(self.part_size).max(1)).unwrap_or(u32::MAX)
    }

    /// The bytes of part `number`, from 1; `None` past the last part.
    pub fn part(&self, number: u32) -> Option<ByteRange> {
        if number == 0 || number > self.count() {
            return None;
        }
        let start = u64::from(number - 1).checked_mul(self.part_size)?;
        Some(ByteRange { start, len: self.part_size.min(self.size.saturating_sub(start)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(size: u64) -> PartPlan {
        PartPlan::for_size(ByteSize::from_bytes(size))
    }

    #[test]
    fn a_file_within_one_part_is_one_piece_and_a_larger_one_has_parts_of_16_mib() {
        for size in [0, 1, PART_SIZE - 1, PART_SIZE] {
            let plan = plan(size);
            assert!(plan.is_single() && plan.count() == 1, "{size}");
            assert_eq!(plan.part(1), Some(ByteRange { start: 0, len: size }));
            assert_eq!(plan.part(2), None);
        }
        let plan = plan(PART_SIZE * 3 + 5);
        assert!(!plan.is_single());
        assert_eq!((plan.count(), plan.part_size().as_bytes()), (4, PART_SIZE));
        assert_eq!(plan.part(0), None, "parts count from 1");
        assert_eq!(plan.part(3), Some(ByteRange { start: PART_SIZE * 2, len: PART_SIZE }));
        assert_eq!(plan.part(4), Some(ByteRange { start: PART_SIZE * 3, len: 5 }), "the rest");
        assert_eq!(plan.part(5), None);
    }

    #[test]
    fn parts_grow_in_whole_mebibytes_when_16_mib_would_need_more_than_10000() {
        let at_limit = plan(PART_SIZE * MAX_PARTS);
        assert_eq!((at_limit.count(), at_limit.part_size().as_bytes()), (10_000, PART_SIZE));
        let above = plan(PART_SIZE * MAX_PARTS + 1);
        assert_eq!(above.part_size().as_bytes(), 17 * MIB, "the next whole mebibyte");
        assert!(u64::from(above.count()) <= MAX_PARTS);
        // 1 TiB: every part but the last the same size, the parts cover the file exactly.
        let large = plan(1 << 40);
        let count = large.count();
        assert!(u64::from(count) <= MAX_PARTS && large.part_size().as_bytes().is_multiple_of(MIB));
        let first = large.part(1).unwrap().len;
        assert!((1..count).all(|n| large.part(n).unwrap().len == first), "equal sizes");
        let last = large.part(count).unwrap();
        assert!(last.len > 0 && last.len <= first);
        assert_eq!(last.start + last.len, 1 << 40);
    }

    /// Every whole number of mebibytes that a build may cut a clip into, for clips up to 3 GiB. Two
    /// cuts give the same count only for files of fewer parts than one has mebibytes.
    #[test]
    fn the_count_of_an_objects_parts_says_how_it_was_cut() {
        let etag = |parts: u32| format!("\"d41d8cd98f00b204e9800998ecf8427e-{parts}\"");
        for size in (1..3 << 10).step_by(7).map(|mib| ByteSize::from_bytes(mib * MIB - 4_321)) {
            for each in 5..=16_u32 {
                let cut = PartPlan::cut(size, u64::from(each) * MIB);
                let is_sure = each == 5 || each == 16 || cut.count() > each;
                if is_sure {
                    let found = PartPlan::of_object(size, PART_SIZE, &etag(cut.count()));
                    let is_whole = found.count() == 1 && cut.count() == 1;
                    assert!(found == cut || is_whole, "{found:?} for {cut:?}");
                }
            }
        }
        // What a later build may choose: whatever count it wants, there is a cut that is found.
        for size in [40 * MIB, 100 * MIB - 1, 341 * MIB + 7, 5 << 30].map(ByteSize::from_bytes) {
            for each in 5..=64 {
                let count = PartPlan::cut(size, each * MIB).count();
                let found = PartPlan::of_object(size, PART_SIZE, &etag(count));
                assert_eq!(found.count(), count, "{size} in parts of {each} MiB");
                assert_eq!(PartPlan::of_object(size, PART_SIZE, &etag(found.count())), found);
            }
        }
        let size = ByteSize::from_bytes(100 * MIB);
        for other in ["\"d41d8cd98f00b204e9800998ecf8427e\"", "opaque-1", "", &etag(0), &etag(50)] {
            assert_eq!(PartPlan::of_object(size, PART_SIZE, other).count(), 7, "{other}");
        }
    }

    #[test]
    fn a_journal_part_size_must_cut_the_file_into_at_most_10000_parts() {
        let size = ByteSize::from_bytes(PART_SIZE * 4);
        assert_eq!(PartPlan::with_part_size(size, PART_SIZE), Some(PartPlan::for_size(size)));
        assert_eq!(PartPlan::with_part_size(size, 0), None);
        assert_eq!(PartPlan::with_part_size(size, 1024), None, "65,536 parts");
    }
}
