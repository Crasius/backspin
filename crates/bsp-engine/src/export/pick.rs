//! Which of the clip's frames an export encodes: the frame-rate cut.
//!
//! A cap below the clip's rate picks, for each tick of the new rate, the clip's frame at that
//! time: the last one that starts at or before the tick. 120 to 60 is every second frame;
//! 144 to 60 is five of twelve, in steps of two and three frames. Nothing is blended: a blend
//! smears a shooter. Every frame is still decoded, since frames predict each other; the frames
//! not picked are dropped before they are copied, painted, scaled or encoded.
//!
//! A frame that lasts longer than one tick of the new rate (a hole in the clip's own timing) is
//! shown once per tick it covers, so the new file's frame times stay constant.
//!
//! The arithmetic is exact: a tick `k` of a rate `num / den` lies at `k * den / num` seconds,
//! compared with the frames' starts in the clip's own ticks without rounding either.

use bsp_model::units::FrameRate;

/// The frames of the new file (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pick {
    /// For each frame of the new file the presented frame it shows, 0 the first of the part,
    /// never descending.
    shown: Vec<u32>,
}

impl Pick {
    /// Every frame once: the new file keeps the clip's frames at their own times.
    pub(crate) fn every(frames: usize) -> Self {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        Self { shown: (0..frames).collect() }
    }

    /// One frame per tick of `rate`. `starts` holds when each presented frame starts, from the
    /// first one's start, in ticks of `timescale` a second, ascending; `end` is where the last
    /// one ends.
    pub(crate) fn at_rate(starts: &[i64], end: i64, timescale: u32, rate: FrameRate) -> Self {
        let per_tick = i128::from(rate.den) * i128::from(timescale);
        let num = i128::from(rate.num);
        let mut shown = Vec::new();
        let mut frame = 0usize;
        if per_tick <= 0 || num <= 0 || starts.is_empty() {
            return Self { shown };
        }
        // Tick `k` lies at `k * per_tick / num` of the clip's ticks.
        let mut at = 0i128;
        while at < i128::from(end) * num {
            while starts.get(frame + 1).is_some_and(|next| i128::from(*next) * num <= at) {
                frame += 1;
            }
            shown.push(u32::try_from(frame).unwrap_or(u32::MAX));
            at += per_tick;
        }
        Self { shown }
    }

    /// Shows the first frame `count` times more, before all others.
    pub(crate) fn hold(&mut self, count: usize) {
        let first = self.shown.first().copied().unwrap_or(0);
        self.shown.splice(0..0, std::iter::repeat_n(first, count));
    }

    /// The frames of the new file.
    pub(crate) fn frames(&self) -> usize {
        self.shown.len()
    }

    /// How many frames of the new file show presented frame `presented`: 0 for a frame the cut
    /// drops.
    pub(crate) fn shows(&self, presented: usize) -> usize {
        let Ok(presented) = u32::try_from(presented) else { return 0 };
        let from = self.shown.partition_point(|shown| *shown < presented);
        let to = self.shown.partition_point(|shown| *shown <= presented);
        to - from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The clip's base, as `bsp_media::VideoSpec` picks it for 60, 120 and 144 fps.
    const TICKS: u32 = 90_000;

    /// The starts of `count` frames at `fps`, and the end of the last.
    fn stamps(fps: u32, count: usize) -> (Vec<i64>, i64) {
        let ticks = i64::from(TICKS / fps);
        let starts: Vec<i64> = (0i64..).take(count).map(|frame| frame * ticks).collect();
        let end = starts.last().map_or(0, |last| last + ticks);
        (starts, end)
    }

    fn steps(pick: &Pick) -> Vec<u32> {
        pick.shown.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }

    #[test]
    fn a_held_first_frame_shows_before_all_others() {
        let mut pick = Pick::every(3);
        pick.hold(4);
        assert_eq!((pick.frames(), pick.shows(0), pick.shows(1), pick.shows(2)), (7, 5, 1, 1));
    }

    #[test]
    fn a_cut_picks_the_frame_at_each_tick_of_the_new_rate() {
        // 120 to 60: every second frame.
        let (starts, end) = stamps(120, 240);
        let half = Pick::at_rate(&starts, end, TICKS, FrameRate::fps(60));
        assert_eq!(half.frames(), 120, "two seconds at 60");
        assert!(steps(&half).iter().all(|step| *step == 2), "{:?}", &half.shown[..8]);
        assert_eq!((half.shows(0), half.shows(1), half.shows(238), half.shows(239)), (1, 0, 1, 0));

        // 144 to 60: five of twelve, in steps of two and three frames.
        let (starts, end) = stamps(144, 288);
        let cut = Pick::at_rate(&starts, end, TICKS, FrameRate::fps(60));
        assert_eq!(cut.frames(), 120);
        assert_eq!(cut.shown[..11], [0, 2, 4, 7, 9, 12, 14, 16, 19, 21, 24]);
        assert_eq!(steps(&cut)[..10], [2, 2, 3, 2, 3, 2, 2, 3, 2, 3]);
        let kept = (0..12).filter(|frame| cut.shows(*frame) == 1).count();
        assert_eq!(kept, 5, "five of every twelve");

        // 60 to 60: every frame once, as without a cut.
        let (starts, end) = stamps(60, 90);
        let same = Pick::at_rate(&starts, end, TICKS, FrameRate::fps(60));
        assert_eq!(same, Pick::every(90));
        assert!((0..90).all(|frame| same.shows(frame) == 1) && same.shows(90) == 0);

        // 60 to 30, and a rate that is no whole number.
        let half = Pick::at_rate(&starts, end, TICKS, FrameRate::fps(30));
        assert_eq!((half.frames(), half.shown[..4].to_vec()), (45, vec![0, 2, 4, 6]));
        let ntsc = Pick::at_rate(&starts, end, TICKS, FrameRate::new(30_000, 1001));
        assert_eq!((ntsc.frames(), ntsc.shown[..4].to_vec()), (45, vec![0, 2, 4, 6]));
    }

    #[test]
    fn the_last_tick_lies_inside_the_part_and_a_long_frame_fills_its_ticks() {
        // 1.5 frames of the new rate: two ticks, at 0 and at one frame.
        let (starts, _) = stamps(120, 3);
        let pick = Pick::at_rate(&starts, 3 * 750, TICKS, FrameRate::fps(60));
        assert_eq!(pick.shown, [0, 2]);
        // A frame that stays for a quarter second at 60: shown at each of its fifteen ticks.
        let held = Pick::at_rate(&[0, 22_500, 24_000], 25_500, TICKS, FrameRate::fps(60));
        assert_eq!((held.shows(0), held.shows(1), held.shows(2)), (15, 1, 1));
        assert_eq!(held.frames(), 17);
        assert_eq!(Pick::at_rate(&[], 0, TICKS, FrameRate::fps(60)).frames(), 0);
        assert_eq!(Pick::at_rate(&[0], 1_500, TICKS, FrameRate::new(0, 1)).frames(), 0);
    }
}
