//! Which decoded frame the screen shows: the newest whose presentation time is not after the clock.
//! Frames arrive in presentation order; the older due ones are dropped unseen, and the ones not yet
//! due wait here for their time. The frame on screen stays until a newer one is due, so a late
//! decoder freezes the picture instead of blanking it.
//!
//! The queue holds what the decode thread sent ahead of the clock while playing: at most its lead
//! (`decode::LEAD`), because the thread counts a frame as pending until it leaves this queue.

use std::collections::VecDeque;

use bsp_model::time::TimeSpan;

/// Something with a presentation time.
pub(crate) trait Timed {
    fn at(&self) -> TimeSpan;
}

pub(crate) struct DueQueue<T> {
    frames: VecDeque<T>,
}

impl<T: Timed> DueQueue<T> {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self { frames: VecDeque::with_capacity(capacity) }
    }

    /// Queues a frame after the ones already waiting.
    pub(crate) fn push(&mut self, frame: T) {
        self.frames.push_back(frame);
    }

    /// The newest frame due at `position`; `dropped` gets each older due one, which nobody sees.
    pub(crate) fn take_due(&mut self, position: TimeSpan, mut dropped: impl FnMut(T)) -> Option<T> {
        let mut due = None;
        while self.frames.front().is_some_and(|frame| frame.at() <= position) {
            if let Some(older) = due.replace(self.frames.pop_front()?) {
                dropped(older);
            }
        }
        due
    }

    /// The presentation time of the next frame not yet due.
    pub(crate) fn upcoming(&self) -> Option<TimeSpan> {
        self.frames.front().map(Timed::at)
    }

    /// Empties the queue, handing every frame to `dropped`.
    pub(crate) fn clear(&mut self, dropped: impl FnMut(T)) {
        self.frames.drain(..).for_each(dropped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Frame(i64);

    impl Timed for Frame {
        fn at(&self) -> TimeSpan {
            TimeSpan::from_millis(self.0)
        }
    }

    fn queue(times: &[i64]) -> DueQueue<Frame> {
        let mut queue = DueQueue::with_capacity(times.len());
        for &ms in times {
            queue.push(Frame(ms));
        }
        queue
    }

    #[test]
    fn the_newest_frame_not_after_the_clock_shows_and_the_older_due_ones_drop() {
        let mut queue = queue(&[0, 33, 66, 100]);
        let mut dropped = Vec::new();
        let shown = queue.take_due(TimeSpan::from_millis(50), |frame| dropped.push(frame.0));
        assert_eq!(shown.map(|frame| frame.0), Some(33));
        assert_eq!(dropped, [0]);
        // 66 ms is not due at 50 ms: nothing new, the frame on screen stays.
        assert!(queue.take_due(TimeSpan::from_millis(50), |_| unreachable!()).is_none());
        assert_eq!(queue.upcoming(), Some(TimeSpan::from_millis(66)));
        // A frame due exactly now shows.
        let shown = queue.take_due(TimeSpan::from_millis(100), |frame| dropped.push(frame.0));
        assert_eq!(shown.map(|frame| frame.0), Some(100));
        assert_eq!(dropped, [0, 66]);
        assert_eq!(queue.upcoming(), None);
    }
}
