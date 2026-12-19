//! The order of the encoder's output slots: a fixed ring of slot indices, filled at the tail by
//! `submit` and emptied at the head by `drain`, because NVENC's outputs must be locked in submit
//! order (`nvEncodeAPI.h`, `NvEncEncodePicture`).
//!
//! Capacity: the queue depth (budget 2 frames in flight, PL-07). Overflow policy: back-pressure.
//! A full ring makes `submit` answer `Busy` and nothing is dropped here; the caller drops its
//! oldest unencoded frame and counts it (PL-02).

#[derive(Debug)]
pub(crate) struct SlotRing {
    head: usize,
    len: usize,
    capacity: usize,
}

impl SlotRing {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { head: 0, len: 0, capacity }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// The slot the next submit fills, or `None` while every slot is in flight.
    pub(crate) fn next_free(&self) -> Option<usize> {
        if self.len >= self.capacity {
            return None;
        }
        Some((self.head + self.len) % self.capacity)
    }

    /// Marks the slot `next_free` named as in flight.
    pub(crate) fn push(&mut self) {
        debug_assert!(self.len < self.capacity, "push into a full slot ring");
        self.len = (self.len + 1).min(self.capacity);
    }

    /// The slot submitted longest ago, or `None` when nothing is in flight.
    pub(crate) fn oldest(&self) -> Option<usize> {
        (self.len > 0).then_some(self.head)
    }

    /// Frees the slot `oldest` named.
    pub(crate) fn pop(&mut self) {
        if self.len == 0 {
            return;
        }
        self.head = (self.head + 1) % self.capacity;
        self.len -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_ring_refuses_until_the_oldest_is_freed() {
        let mut ring = SlotRing::new(2);
        assert_eq!(ring.next_free(), Some(0));
        ring.push();
        assert_eq!(ring.next_free(), Some(1));
        ring.push();
        assert_eq!(ring.next_free(), None);
        assert_eq!(ring.oldest(), Some(0));
        ring.pop();
        assert_eq!(ring.next_free(), Some(0));
        assert_eq!(ring.oldest(), Some(1));
    }

    #[test]
    fn slots_come_back_in_submit_order_across_wrap_around() {
        let mut ring = SlotRing::new(3);
        let mut submitted = Vec::new();
        let mut drained = Vec::new();
        for step in 0..20 {
            if let Some(slot) = ring.next_free() {
                submitted.push(slot);
                ring.push();
            }
            if step % 3 == 2 {
                while let Some(slot) = ring.oldest() {
                    drained.push(slot);
                    ring.pop();
                }
            }
        }
        while let Some(slot) = ring.oldest() {
            drained.push(slot);
            ring.pop();
        }
        assert_eq!(submitted, drained);
        assert_eq!(ring.len(), 0);
        ring.pop();
        assert_eq!(ring.oldest(), None);
    }
}
