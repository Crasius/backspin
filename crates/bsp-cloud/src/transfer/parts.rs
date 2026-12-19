//! How a file is cut into parts (`docs/architecture.md`, Cloud, The upload).
//!
//! A file within one part is one `PutObject`. A larger one is a multipart upload with parts of
//! [`PART_SIZE`], or larger when the file would need more than [`MAX_PARTS`] parts; every part
//! but the last has the same size, which R2 requires \[docs: Multipart upload\].
//! A larger part size is a whole number of mebibytes, so the same file always gets the same
//! cut: a download checks a multipart `ETag` by cutting what it read the same way.
//!
//! The limits are the targets' own \[docs\]: parts 1 to 10,000 and 5 MiB to
//! 5 GiB each. Nothing here enforces the 5 GiB: a file that would need a larger part is
//! above 48 TiB, and the target says so itself.

use bsp_model::units::ByteSize;

use crate::target::ByteRange;

/// The size of every part but the last: 16 MiB (our own).
pub const PART_SIZE: u64 = 16 << 20;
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

    #[test]
    fn a_smaller_least_part_cuts_smaller_until_it_would_need_more_than_10000_parts() {
        let small = PartPlan::cut(ByteSize::from_bytes(3500), 1000);
        assert_eq!((small.count(), small.part_size().as_bytes()), (4, 1000));
        assert_eq!(PartPlan::cut(ByteSize::from_bytes(3500), 0).part_size().as_bytes(), 1);
        let many = PartPlan::cut(ByteSize::from_bytes(10_000_001), 1000);
        assert_eq!((many.count(), many.part_size().as_bytes()), (10, MIB));
    }

    #[test]
    fn a_journal_part_size_must_cut_the_file_into_at_most_10000_parts() {
        let size = ByteSize::from_bytes(PART_SIZE * 4);
        assert_eq!(PartPlan::with_part_size(size, PART_SIZE), Some(PartPlan::for_size(size)));
        assert_eq!(PartPlan::with_part_size(size, 0), None);
        assert_eq!(PartPlan::with_part_size(size, 1024), None, "65,536 parts");
    }
}
