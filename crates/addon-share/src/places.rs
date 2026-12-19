//! The places of the Bring backs (`crate::front`; `bsp_addon::message::action`, A selection), as
//! the S3 add-on's (`addon_cloud_s3`'s `places`).
//!
//! A Bring back picked on a multi-selection arrives as one job per selected clip, and each download
//! takes the line and the disk as fast as they go (no speed limit applies to it). So
//! [`BACKS_AT_ONCE`] of them run at once and the others wait in the order they came ([`Places`]). A
//! job that waits holds no thread: the job that ends takes the next one over. The app shows a
//! waiting clip as being brought back, without a percent, and can stop it like a running one.
//!
//! [`BACKS_AT_ONCE`] is our own number: enough that a selection of small clips does not crawl
//! one by one, few enough that the downloads of a large selection do not each get a sliver of
//! the line and that a game running beside them (a Bring back passes the game gate) sees four
//! writers on the disk, not a hundred. No measurement on a real line chose it.

use std::collections::VecDeque;

/// Bring backs that download at once (module doc; our own).
pub(crate) const BACKS_AT_ONCE: usize = 4;

/// Who runs and who waits (module doc).
pub(crate) struct Places<J> {
    taken: usize,
    waiting: VecDeque<J>,
}

impl<J> Default for Places<J> {
    fn default() -> Self {
        Self { taken: 0, waiting: VecDeque::new() }
    }
}

impl<J> Places<J> {
    /// `job` back when a place is free, which it then holds until [`Self::leave`]; else it
    /// waits here.
    pub(crate) fn enter(&mut self, job: J) -> Option<J> {
        if self.taken < BACKS_AT_ONCE {
            self.taken += 1;
            return Some(job);
        }
        self.waiting.push_back(job);
        None
    }

    /// A job that held a place ended: the job that waited longest takes the place over, or the
    /// place is free.
    pub(crate) fn leave(&mut self) -> Option<J> {
        let next = self.waiting.pop_front();
        if next.is_none() {
            self.taken = self.taken.saturating_sub(1);
        }
        next
    }

    /// Takes the waiting job `is_it` names out of the line: the user stopped it.
    pub(crate) fn withdraw(&mut self, is_it: impl Fn(&J) -> bool) -> Option<J> {
        let at = self.waiting.iter().position(is_it)?;
        self.waiting.remove(at)
    }
}

#[cfg(test)]
mod tests {
    use super::{BACKS_AT_ONCE, Places};

    #[test]
    fn jobs_beyond_the_places_wait_in_order_and_take_over_from_the_ones_that_end() {
        let mut places = Places::default();
        let ran: Vec<usize> = (0..BACKS_AT_ONCE + 3).filter_map(|job| places.enter(job)).collect();
        assert_eq!(ran, (0..BACKS_AT_ONCE).collect::<Vec<_>>(), "the first ones run");
        let second = BACKS_AT_ONCE + 1;
        assert_eq!(places.withdraw(|job| *job == second), Some(second), "stopped while waiting");
        assert_eq!(places.withdraw(|job| *job == 0), None, "a running job is not in the line");
        assert_eq!(places.leave(), Some(BACKS_AT_ONCE), "the one that waited longest");
        assert_eq!(places.leave(), Some(BACKS_AT_ONCE + 2));
        assert_eq!(places.leave(), None, "nobody waits: the place is free");
        assert_eq!(places.enter(99), Some(99), "and the next job runs at once");
        assert_eq!(places.enter(100), None, "the places are taken again");
    }
}
