//! The mean time from submit to packet that the encoder thread publishes once a second
//! (`encode_latency_us`, `super`, Statistics).

use bsp_model::time::{TimeSpan, Timestamp};

/// Submit times kept for the latency mean: more than the encoder's slots.
const LATENCY_SLOTS: usize = 8;

/// Submit times in submit order, which is the encoder's packet order.
#[derive(Debug, Default)]
pub(super) struct Latency {
    submitted: [Timestamp; LATENCY_SLOTS],
    head: usize,
    len: usize,
    sum: TimeSpan,
    count: i64,
}

impl Latency {
    pub(super) fn submitted(&mut self, at: Timestamp) {
        let index = (self.head + self.len) % LATENCY_SLOTS;
        if let Some(slot) = self.submitted.get_mut(index) {
            *slot = at;
        }
        if self.len == LATENCY_SLOTS {
            self.head = (self.head + 1) % LATENCY_SLOTS;
        } else {
            self.len += 1;
        }
    }

    pub(super) fn drained(&mut self, at: Timestamp) {
        if self.len == 0 {
            return;
        }
        let submitted = self.submitted.get(self.head).copied().unwrap_or(at);
        self.head = (self.head + 1) % LATENCY_SLOTS;
        self.len -= 1;
        self.sum = self.sum + at.since(submitted);
        self.count += 1;
    }

    pub(super) fn take_mean_us(&mut self) -> Option<u32> {
        let count = std::mem::take(&mut self.count);
        let sum = std::mem::take(&mut self.sum);
        let mean_hns = sum.as_hns().checked_div(count)?;
        Some(u32::try_from(mean_hns / 10).unwrap_or(u32::MAX))
    }
}
