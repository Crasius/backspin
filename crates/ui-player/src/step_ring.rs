//! Frame stepping without a re-decode: the decoded neighbours of the paused frame.
//!
//! AV1 frames decode only forward from a keyframe, so one step back costs a decode from the
//! keyframe before it, up to a whole GOP (a second of frames). After a paused exact seek the
//! decode thread sends the frames it passed on its way to the target (up to `decode::BEHIND`)
//! and decodes a few after it (`decode::AHEAD`); this ring keeps them by sample index. A step to a
//! frame the ring holds shows it at once; a miss asks the decode thread for an exact seek, which
//! fills the ring around the new frame again.
//!
//! The ring lives on the UI thread and only while paused: playing empties it (the frames after the
//! shown one go to the due queue and play), closing the clip drops it (UM-02). Its capacity is
//! `BEHIND + AHEAD + 1`, our budget: ten 1440p 8-bit 4:2:0 frames are 55 MB of pictures.

use std::collections::VecDeque;
use std::ops::RangeInclusive;

pub(crate) struct StepRing<T> {
    /// Sorted by index, one entry per index.
    entries: VecDeque<(usize, T)>,
    capacity: usize,
}

/// Where a step lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// The ring holds the frame.
    Hit(usize),
    /// The frame must be decoded.
    Miss(usize),
    /// The step would leave the presented frames.
    Edge,
}

impl<T> StepRing<T> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { entries: VecDeque::with_capacity(capacity + 1), capacity: capacity.max(1) }
    }

    /// Files frame `index`, replacing an older copy; beyond the capacity the frame farthest from
    /// `around` (the frame on screen) goes.
    pub(crate) fn insert(&mut self, index: usize, frame: T, around: usize) {
        match self.entries.binary_search_by_key(&index, |(i, _)| *i) {
            Ok(at) => {
                if let Some(entry) = self.entries.get_mut(at) {
                    entry.1 = frame;
                }
            }
            Err(at) => self.entries.insert(at, (index, frame)),
        }
        while self.entries.len() > self.capacity {
            let front = self.entries.front().map_or(0, |(i, _)| i.abs_diff(around));
            let back = self.entries.back().map_or(0, |(i, _)| i.abs_diff(around));
            if front >= back {
                self.entries.pop_front();
            } else {
                self.entries.pop_back();
            }
        }
    }

    pub(crate) fn get(&self, index: usize) -> Option<&T> {
        let at = self.entries.binary_search_by_key(&index, |(i, _)| *i).ok()?;
        self.entries.get(at).map(|(_, frame)| frame)
    }

    /// The highest index held.
    #[cfg(test)]
    fn last(&self) -> Option<usize> {
        self.entries.back().map(|(i, _)| *i)
    }

    /// Hands every frame after `index` to `take` in order, then empties the ring.
    pub(crate) fn drain_after(&mut self, index: usize, mut take: impl FnMut(usize, T)) {
        for (i, frame) in self.entries.drain(..) {
            if i > index {
                take(i, frame);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    /// A step of `delta` frames from `from`, inside the `presented` sample indices.
    pub(crate) fn step(&self, from: usize, delta: i32, presented: &RangeInclusive<usize>) -> Step {
        let target = isize::try_from(delta)
            .ok()
            .and_then(|delta| from.checked_add_signed(delta))
            .filter(|target| presented.contains(target));
        match target {
            Some(target) if self.get(target).is_some() => Step::Hit(target),
            Some(target) => Step::Miss(target),
            None => Step::Edge,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring of 8 around frame 15, filled the way a paused exact seek fills it.
    fn filled() -> StepRing<usize> {
        let mut ring = StepRing::new(8);
        for index in 10..=18 {
            ring.insert(index, index * 100, 15);
        }
        ring
    }

    #[test]
    fn steps_forward_and_back_inside_the_ring_need_no_decode() {
        let ring = filled();
        let presented = 0..=89;
        // Capacity 8 around 15: the frame farthest from it (10 or 18) went first.
        assert_eq!(ring.len(), 8);
        let mut at = 15;
        for delta in [1, 1, -1, -1, -1, -1, 1] {
            match ring.step(at, delta, &presented) {
                Step::Hit(target) => {
                    assert_eq!(ring.get(target), Some(&(target * 100)));
                    at = target;
                }
                other => panic!("step {delta} from {at}: {other:?}"),
            }
        }
        assert_eq!(at, 14);
        // Beyond the ring: a decode; beyond the clip: nothing.
        assert_eq!(ring.step(11, -2, &presented), Step::Miss(9));
        assert_eq!(ring.step(0, -1, &presented), Step::Edge);
        assert_eq!(ring.step(89, 1, &presented), Step::Edge);
    }

    #[test]
    fn a_full_ring_keeps_the_neighbourhood_of_the_shown_frame() {
        let mut ring = filled();
        // Stepping forward past the ring: the decode thread adds 19 and 20 around 19.
        ring.insert(19, 1900, 19);
        ring.insert(20, 2000, 19);
        assert_eq!(ring.get(11), None, "the farthest frames behind went");
        assert!((13..=20).all(|i| ring.get(i).is_some()));
        // The same frame again replaces the old copy.
        ring.insert(20, 2001, 19);
        assert_eq!((ring.get(20), ring.len(), ring.last()), (Some(&2001), 8, Some(20)));
        let mut after = Vec::new();
        ring.drain_after(17, |index, _| after.push(index));
        assert_eq!((after, ring.len()), (vec![18, 19, 20], 0));
    }
}
