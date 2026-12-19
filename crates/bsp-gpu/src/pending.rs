//! The bookkeeping of a ring of GPU results the CPU reads back later: the region masks' staging
//! buffers and the timer's query sets. Pure, so its policy is tested without a GPU.
//!
//! - Capacity `N` is fixed (3 staging buffers for the region pass, so the CPU maps a result about
//!   two submissions after it was written and neither side waits, DT-04).
//! - A submission takes a free slot; when every slot still waits for its read-back, it takes the
//!   oldest one and counts the drop (drop oldest: the newest result is the one a detector needs).
//! - Reads happen oldest first, so results come out in submission order.

/// `N` slots, each free or holding the tag of a pending result.
#[derive(Debug)]
pub(crate) struct PendingRing<T: Copy, const N: usize> {
    slots: [Option<(u64, T)>; N],
    next_seq: u64,
    dropped: u64,
}

impl<T: Copy, const N: usize> PendingRing<T, N> {
    pub(crate) const fn new() -> Self {
        Self { slots: [None; N], next_seq: 0, dropped: 0 }
    }

    /// The slot for a new result tagged `tag` (module doc: free slot, else the oldest pending).
    pub(crate) fn push(&mut self, tag: T) -> usize {
        let slot = self.slots.iter().position(Option::is_none).unwrap_or_else(|| {
            self.dropped += 1;
            self.oldest().map_or(0, |(slot, _)| slot)
        });
        let seq = self.next_seq;
        self.next_seq += 1;
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = Some((seq, tag));
        }
        slot
    }

    /// The oldest pending slot and its tag.
    pub(crate) fn oldest(&self) -> Option<(usize, T)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, entry)| entry.map(|(seq, tag)| (seq, slot, tag)))
            .min_by_key(|&(seq, _, _)| seq)
            .map(|(_, slot, tag)| (slot, tag))
    }

    /// Marks `slot` as read.
    pub(crate) fn complete(&mut self, slot: usize) {
        if let Some(entry) = self.slots.get_mut(slot) {
            *entry = None;
        }
    }

    /// Results overwritten before they were read.
    pub(crate) const fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_out_in_submission_order() {
        let mut ring = PendingRing::<u32, 3>::new();
        let a = ring.push(10);
        let b = ring.push(11);
        assert_ne!(a, b);
        assert_eq!(ring.oldest(), Some((a, 10)));
        ring.complete(a);
        assert_eq!(ring.oldest(), Some((b, 11)));
        ring.complete(b);
        assert_eq!(ring.oldest(), None);
    }

    #[test]
    fn a_full_ring_overwrites_the_oldest_result_and_counts_it() {
        let mut ring = PendingRing::<u32, 3>::new();
        let first = ring.push(1);
        ring.push(2);
        ring.push(3);
        assert_eq!(ring.dropped(), 0);
        assert_eq!(ring.push(4), first, "the oldest slot is reused");
        assert_eq!(ring.dropped(), 1);
        let order: Vec<u32> = std::iter::from_fn(|| {
            let (slot, tag) = ring.oldest()?;
            ring.complete(slot);
            Some(tag)
        })
        .collect();
        assert_eq!(order, [2, 3, 4]);
    }

    #[test]
    fn a_freed_slot_is_reused_before_any_drop() {
        let mut ring = PendingRing::<u32, 3>::new();
        ring.push(1);
        let middle = ring.push(2);
        ring.push(3);
        ring.complete(middle);
        assert_eq!(ring.push(4), middle);
        assert_eq!(ring.dropped(), 0);
    }
}
