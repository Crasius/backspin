//! [`HandOff`]: the bounded hand-over between two frame-path threads (PL-01, PL-02, RS-ENG-03).
//!
//! - **Bound and overflow.** `N` items in a fixed array; a push into a full hand-off evicts the
//!   oldest item (drop oldest: the newest frame is the one worth encoding). The evicted item goes
//!   back to the caller, which counts it in `frames_dropped` and drops it (a texture lease
//!   returning to its pool) outside the lock.
//! - **Lock.** A `Mutex` held only to move one item in or out: a few words, never across a GPU
//!   call or a wait. PL-01 allows a lock held for a copy; a lock-free ring could not evict from the
//!   producer's side.
//! - **Wake.** The consumer registers its thread once; every push unparks it, so the consumer
//!   waits only for input (`thread::park_timeout`) and never polls faster than its own tick.
//! - Nothing allocates after `new`.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::Thread;

pub(crate) struct HandOff<T, const N: usize> {
    slots: Mutex<Slots<T, N>>,
    consumer: OnceLock<Thread>,
}

struct Slots<T, const N: usize> {
    items: [Option<T>; N],
    /// The index of the oldest item.
    head: usize,
    len: usize,
}

impl<T, const N: usize> HandOff<T, N> {
    pub(crate) fn new() -> Self {
        let slots = Slots { items: [const { None }; N], head: 0, len: 0 };
        Self { slots: Mutex::new(slots), consumer: OnceLock::new() }
    }

    /// Makes the calling thread the one [`Self::push`] wakes.
    pub(crate) fn register_consumer(&self) {
        // Each hand-off has one consumer thread, which registers once; a second call keeps it.
        let _registered = self.consumer.set(std::thread::current());
    }

    /// Queues `item` and wakes the consumer. When the hand-off is full the oldest item comes back
    /// for the caller to count and drop.
    #[must_use = "an evicted item is a dropped frame to count"]
    pub(crate) fn push(&self, item: T) -> Option<T> {
        let evicted = {
            let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            let evicted = if slots.len == N { slots.pop() } else { None };
            slots.push(item);
            evicted
        };
        if let Some(consumer) = self.consumer.get() {
            consumer.unpark();
        }
        evicted
    }

    /// The oldest item, if any.
    pub(crate) fn pop(&self) -> Option<T> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner).pop()
    }
}

impl<T, const N: usize> Slots<T, N> {
    fn push(&mut self, item: T) {
        let at = (self.head + self.len) % N;
        if let Some(slot) = self.items.get_mut(at) {
            *slot = Some(item);
            self.len += 1;
        }
    }

    fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let item = self.items.get_mut(self.head)?.take();
        self.head = (self.head + 1) % N;
        self.len -= 1;
        item
    }
}

#[cfg(test)]
mod tests {
    use bsp_testkit::count_allocations;

    use super::*;

    #[test]
    fn a_full_hand_off_returns_the_oldest_item() {
        let queue: HandOff<u32, 2> = HandOff::new();
        assert_eq!(queue.push(1), None);
        assert_eq!(queue.push(2), None);
        assert_eq!(queue.push(3), Some(1));
        assert_eq!(queue.pop(), Some(2));
        assert_eq!(queue.push(4), None);
        assert_eq!((queue.pop(), queue.pop(), queue.pop()), (Some(3), Some(4), None));
    }

    #[test]
    fn push_and_pop_allocate_nothing() {
        let queue: HandOff<u64, 2> = HandOff::new();
        queue.register_consumer();
        let ((), allocations) = count_allocations(|| {
            for i in 0..10_000 {
                let _evicted = queue.push(i);
                let _evicted = queue.push(i + 1);
                let _evicted = queue.push(i + 2);
                let _item = queue.pop();
            }
        });
        assert_eq!(allocations, 0);
    }
}
