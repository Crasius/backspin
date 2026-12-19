//! The user's in and out points on the frame grid ([`super::frames::Grid`]).
//!
//! Both points name a frame by its presentation time, out inclusive, as `bsp_media::trim` takes
//! them and as a [`Trim`] holds them: the points an older version kept in the sidecar and the ones
//! the stage keeps for a clip the user left. The kept range runs from the in frame's start to the
//! out frame's end. The in point never passes the out point: setting one beyond the other moves the
//! other to that end of the clip, so the range keeps the frame the user just chose and everything
//! on its side; a dragged handle stops at the other one.

use bsp_model::clip::Trim;
use bsp_model::time::TimeSpan;

use super::frames::Grid;

/// In and out frame of the kept range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrimRange {
    start: TimeSpan,
    end: TimeSpan,
}

impl TrimRange {
    /// The whole clip.
    pub fn full(grid: &Grid) -> Self {
        Self { start: TimeSpan::ZERO, end: grid.last() }
    }

    /// Kept points on this clip's frames; the whole clip without any.
    pub fn from_saved(trim: Option<Trim>, grid: &Grid) -> Self {
        let Some(trim) = trim else { return Self::full(grid) };
        let start = grid.snap(trim.start);
        Self { start, end: grid.snap(trim.end).max(start) }
    }

    /// The in frame's presentation time.
    pub fn start(&self) -> TimeSpan {
        self.start
    }

    /// The out frame's presentation time (out inclusive).
    pub fn end(&self) -> TimeSpan {
        self.end
    }

    /// The end of the out frame: where the kept range stops on the timeline.
    pub fn kept_end(&self, grid: &Grid) -> TimeSpan {
        grid.time(grid.index_at(self.end).saturating_add(1)).min(grid.end())
    }

    /// The presented length of the kept range.
    pub fn kept(&self, grid: &Grid) -> TimeSpan {
        self.kept_end(grid) - self.start
    }

    /// Whether the range keeps every frame.
    pub fn is_full(&self, grid: &Grid) -> bool {
        *self == Self::full(grid)
    }

    /// The range as points to keep; `None` for the whole clip.
    pub fn to_saved(self, grid: &Grid) -> Option<Trim> {
        (!self.is_full(grid)).then_some(Trim { start: self.start, end: self.end })
    }

    /// Sets the in point to the frame at `at`; an in point after the out point takes the out
    /// point to the clip's last frame.
    pub fn set_in(&mut self, at: TimeSpan, grid: &Grid) {
        self.start = grid.snap(at);
        if self.start > self.end {
            self.end = grid.last();
        }
    }

    /// Sets the out point to the frame at `at`; an out point before the in point takes the in
    /// point to the clip's first frame.
    pub fn set_out(&mut self, at: TimeSpan, grid: &Grid) {
        self.end = grid.snap(at);
        if self.end < self.start {
            self.start = TimeSpan::ZERO;
        }
    }

    /// Moves the in point `delta` frames (Trim's Start stepper), stopping at the out frame and
    /// at the clip's first frame.
    pub fn step_in(&mut self, delta: i64, grid: &Grid) {
        let index = grid.step(grid.index_at(self.start), delta);
        self.drag_in(grid.time(index), grid);
    }

    /// Moves the out point `delta` frames (Trim's End stepper), stopping at the in frame and at
    /// the clip's last frame.
    pub fn step_out(&mut self, delta: i64, grid: &Grid) {
        let index = grid.step(grid.index_at(self.end), delta);
        self.drag_out(grid.time(index), grid);
    }

    /// Moves the in handle to the frame at `at`, stopping at the out frame.
    pub fn drag_in(&mut self, at: TimeSpan, grid: &Grid) {
        self.start = grid.snap(at).min(self.end);
    }

    /// Moves the out handle to the frame at `at`, stopping at the in frame.
    pub fn drag_out(&mut self, at: TimeSpan, grid: &Grid) {
        self.end = grid.snap(at).max(self.start);
    }

    /// The same range on another grid (the frame count arrived after the clip opened).
    #[must_use]
    pub fn on(self, grid: &Grid) -> Self {
        let start = grid.snap(self.start);
        Self { start, end: grid.snap(self.end).max(start) }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::units::FrameRate;

    use super::*;

    fn grid() -> Grid {
        Grid::new(FrameRate::fps(30), 90)
    }

    #[test]
    fn points_land_on_frames_and_the_kept_range_ends_after_the_out_frame() {
        let grid = grid();
        let mut range = TrimRange::full(&grid);
        assert!(range.is_full(&grid) && range.to_saved(&grid).is_none());
        range.set_in(grid.time(10) + TimeSpan::from_millis(5), &grid);
        range.set_out(grid.time(40) + TimeSpan::from_millis(20), &grid);
        assert_eq!((range.start(), range.end()), (grid.time(10), grid.time(40)));
        assert_eq!(range.kept_end(&grid), grid.time(41));
        assert_eq!(range.kept(&grid), grid.time(41) - grid.time(10), "31 frames");
        let saved = range.to_saved(&grid).expect("a trim");
        assert_eq!(TrimRange::from_saved(Some(saved), &grid), range, "the sidecar round trip");
        // The last frame's range ends with the clip.
        range.set_out(TimeSpan::from_secs(9), &grid);
        assert_eq!((range.end(), range.kept_end(&grid)), (grid.last(), grid.end()));
    }

    #[test]
    fn a_point_set_beyond_the_other_moves_the_other_to_that_end() {
        let grid = grid();
        let mut range = TrimRange::full(&grid);
        range.set_out(grid.time(20), &grid);
        range.set_in(grid.time(50), &grid);
        assert_eq!((range.start(), range.end()), (grid.time(50), grid.last()));
        range.set_out(grid.time(30), &grid);
        assert_eq!((range.start(), range.end()), (TimeSpan::ZERO, grid.time(30)));
        range.set_in(grid.time(30), &grid);
        assert_eq!((range.start(), range.end()), (grid.time(30), grid.time(30)), "one frame");
    }

    #[test]
    fn a_step_moves_a_point_one_frame_and_stops_at_the_other_and_the_ends() {
        let grid = grid();
        let mut range = TrimRange::full(&grid);
        range.step_in(1, &grid);
        assert_eq!(range.start(), grid.time(1));
        range.step_in(-5, &grid);
        assert_eq!(range.start(), TimeSpan::ZERO, "the first frame");
        range.step_out(-1, &grid);
        assert_eq!(range.end(), grid.time(88));
        range.step_out(3, &grid);
        assert_eq!(range.end(), grid.last(), "the last frame");
        range.set_out(grid.time(10), &grid);
        range.set_in(grid.time(10), &grid);
        range.step_in(1, &grid);
        range.step_out(-1, &grid);
        assert_eq!((range.start(), range.end()), (grid.time(10), grid.time(10)), "one frame");
    }

    #[test]
    fn dragged_handles_stop_at_each_other_and_at_the_clip_ends() {
        let grid = grid();
        let mut range = TrimRange::full(&grid);
        range.set_in(grid.time(20), &grid);
        range.set_out(grid.time(60), &grid);
        range.drag_in(grid.time(75), &grid);
        assert_eq!(range.start(), grid.time(60), "the in handle stops at the out frame");
        range.drag_in(TimeSpan::from_secs(-2), &grid);
        assert_eq!(range.start(), TimeSpan::ZERO);
        range.drag_out(TimeSpan::from_secs(-2), &grid);
        assert_eq!(range.end(), TimeSpan::ZERO, "the out handle stops at the in frame");
        range.drag_out(TimeSpan::from_secs(20), &grid);
        assert_eq!(range.end(), grid.last());
    }

    #[test]
    fn a_saved_trim_beyond_the_clip_is_clamped_to_its_frames() {
        let grid = grid();
        let trim = Trim { start: TimeSpan::from_secs(5), end: TimeSpan::from_secs(9) };
        let range = TrimRange::from_saved(Some(trim), &grid);
        assert_eq!((range.start(), range.end()), (grid.last(), grid.last()));
        let finer = Grid::new(FrameRate::fps(60), 180);
        assert_eq!(range.on(&finer).start(), finer.time(178));
    }
}
