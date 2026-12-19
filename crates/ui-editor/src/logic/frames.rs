//! The clip's frame grid: where each video frame is presented and which frame a time falls on.
//!
//! In and out points sit on frames (rule `ui`, Player and editor). A frame's presentation time is
//! `index / rate` rounded to the nearest 100 ns, the rounding of bsp-media's reader and of the
//! sidecar's [`bsp_model::clip::Trim`], so a point set here maps back to the same sample when the
//! trim runs. The recorder's pacer writes a constant rate, so the grid is the rate and the count
//! of presented frames; a time inside a frame's interval belongs to that frame.

use bsp_model::time::{HNS_PER_SEC, TimeSpan};
use bsp_model::units::FrameRate;

/// The presented frames of a clip: their rate and how many there are (at least one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    rate: FrameRate,
    frames: usize,
}

impl Grid {
    /// `frames` presented frames at `rate`; an invalid rate counts as 30 fps, so the timeline
    /// still has frames to stand on.
    pub fn new(rate: FrameRate, frames: usize) -> Self {
        let rate = if rate.num == 0 || rate.den == 0 { FrameRate::fps(30) } else { rate };
        Self { rate, frames: frames.max(1) }
    }

    /// The grid of a clip whose frame count is not known yet: every frame that starts before
    /// `duration`.
    pub fn estimate(rate: FrameRate, duration: TimeSpan) -> Self {
        let grid = Self::new(rate, 1);
        let last = grid.unclamped_index(duration - TimeSpan::from_hns(1));
        Self::new(rate, last.saturating_add(1))
    }

    pub fn rate(&self) -> FrameRate {
        self.rate
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// When frame `index` is presented.
    pub fn time(&self, index: usize) -> TimeSpan {
        let ticks = i64::try_from(index).unwrap_or(i64::MAX);
        self.rate.as_time_base().span_of(ticks).unwrap_or(TimeSpan::ZERO)
    }

    /// The frame presented at `at`, clamped to the clip's frames.
    pub fn index_at(&self, at: TimeSpan) -> usize {
        self.unclamped_index(at).min(self.frames - 1)
    }

    /// The presentation time of the frame shown at `at`.
    pub fn snap(&self, at: TimeSpan) -> TimeSpan {
        self.time(self.index_at(at))
    }

    /// When the last frame is presented.
    pub fn last(&self) -> TimeSpan {
        self.time(self.frames - 1)
    }

    /// The end of the last frame: the presented video length.
    pub fn end(&self) -> TimeSpan {
        self.time(self.frames)
    }

    /// One frame's length (the gap between frames 0 and 1).
    pub fn frame(&self) -> TimeSpan {
        self.time(1)
    }

    /// The frame at `index` moved by `delta` frames, clamped to the clip.
    pub fn step(&self, index: usize, delta: i64) -> usize {
        let moved = i64::try_from(index).unwrap_or(i64::MAX).saturating_add(delta).max(0);
        usize::try_from(moved).unwrap_or(usize::MAX).min(self.frames - 1)
    }

    /// The last frame starting at or before `at`, without the clip's end.
    fn unclamped_index(&self, at: TimeSpan) -> usize {
        if at <= TimeSpan::ZERO {
            return 0;
        }
        let estimate = i128::from(at.as_hns()) * i128::from(self.rate.num)
            / (i128::from(HNS_PER_SEC) * i128::from(self.rate.den));
        let mut index = usize::try_from(estimate).unwrap_or(usize::MAX);
        // The estimate truncates and the times round: at most one step either way.
        while index > 0 && self.time(index) > at {
            index -= 1;
        }
        while index < usize::MAX && self.time(index + 1) <= at {
            index += 1;
        }
        index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_times_round_like_the_reader_and_every_time_falls_on_its_frame() {
        for rate in [FrameRate::fps(30), FrameRate::fps(144), FrameRate::new(60_000, 1001)] {
            let grid = Grid::new(rate, 100_000);
            for index in [0, 1, 2, 29, 30, 143, 144, 1_000, 59_999, 99_999] {
                let start = grid.time(index);
                let next = grid.time(index + 1);
                assert_eq!(grid.index_at(start), index, "{rate:?} frame {index} start");
                assert_eq!(grid.index_at(next - TimeSpan::from_hns(1)), index, "{rate:?} {index}");
                assert_eq!(grid.snap(start + TimeSpan::from_hns(3)), start);
            }
        }
        // 30 fps: frame 1 at 333 333.3 hns rounds down, frame 2 at 666 666.7 rounds up.
        let grid = Grid::new(FrameRate::fps(30), 90);
        assert_eq!((grid.time(1).as_hns(), grid.time(2).as_hns()), (333_333, 666_667));
        assert_eq!(grid.time(90), TimeSpan::from_secs(3));
    }

    #[test]
    fn indexes_clamp_to_the_clip_and_steps_stop_at_its_ends() {
        let grid = Grid::new(FrameRate::fps(30), 90);
        assert_eq!(grid.index_at(TimeSpan::from_secs(-1)), 0);
        assert_eq!(grid.index_at(TimeSpan::from_secs(10)), 89);
        assert_eq!((grid.last(), grid.end()), (grid.time(89), TimeSpan::from_secs(3)));
        assert_eq!((grid.step(0, -1), grid.step(10, 30), grid.step(80, 30)), (0, 40, 89));
    }

    #[test]
    fn an_estimate_counts_the_frames_that_start_inside_the_duration() {
        let rate = FrameRate::fps(30);
        assert_eq!(Grid::estimate(rate, TimeSpan::from_secs(3)).frames(), 90);
        assert_eq!(Grid::estimate(rate, TimeSpan::from_millis(3_010)).frames(), 91);
        assert_eq!(Grid::estimate(rate, TimeSpan::ZERO).frames(), 1, "never without a frame");
        assert_eq!(Grid::new(FrameRate::new(0, 1), 5).rate(), FrameRate::fps(30));
    }
}
