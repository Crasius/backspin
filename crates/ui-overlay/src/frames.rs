//! Which frames of a layer its add-on is asked for, and when: it draws in a program of its own, so
//! what comes next is asked for before it is there.
//!
//! - **A picture that stands** asks for the one moment it shows, to the millisecond: a seek, a scrub
//!   and a frame step show the layer of the frame the user sees.
//! - **One that runs** asks for stretches of half a second or so ([`Steps::stretch`]), the one it is
//!   in and those of the next `AHEAD` in its direction ([`Moment::stretches`]). They are counted from the
//!   clip's start ([`Steps`]) and begin at a multiple of their length, so each is asked for once.
//!   The page under a layer that goes on by itself (`crate::roll`) is drawn once a second, so it asks for
//!   more than that at once.
//! - **One that begins again** ([`Moment::looping`], the sample the settings play) has its first
//!   stretch after its last.
//! - **At most `MOST_FRAMES` a second** on the screen: of a faster clip each stands for two of its
//!   own or more. An export has every one ([`Steps::every`]).

use backspin_contract::clip::Span;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;

/// The fewest frames of a stretch (ours).
const STRETCH: u32 = 30;
/// How much of the clip beyond the stretch on the screen is asked for (ours): a page that is drawn once a
/// second has half a second left for the add-on's answer.
const AHEAD: TimeSpan = TimeSpan::from_millis(1_500);
/// The most frames of a layer per second (ours: a usual fast screen).
const MOST_FRAMES: u32 = 144;

/// The frames of a layer, counted from the clip's start: `num` of them in `den` seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps {
    num: u32,
    den: u32,
}

impl Steps {
    /// Those for the screen: the frames of a clip of `rate`, or every second, third.. of a faster
    /// one.
    pub fn of(rate: FrameRate) -> Self {
        let every = rate.rounded().div_ceil(MOST_FRAMES).max(1);
        let Self { num, den } = Self::every(rate);
        Self { num, den: den.saturating_mul(every) }
    }

    /// Every frame of a clip of `rate`.
    pub fn every(rate: FrameRate) -> Self {
        let is_one = rate.num > 0 && rate.den > 0;
        if is_one { Self { num: rate.num, den: rate.den } } else { Self { num: 60, den: 1 } }
    }

    /// How many there are, and in how many seconds.
    pub const fn rate(self) -> [u32; 2] {
        [self.num, self.den]
    }

    /// The length of one in microseconds, rounded up: the frames of a stretch are never counted
    /// faster than they come.
    pub fn us(self) -> u32 {
        let us = (u64::from(self.den) * 1_000_000).div_ceil(u64::from(self.num));
        u32::try_from(us).unwrap_or(u32::MAX)
    }

    /// The frames of a stretch: from `STRETCH` on the first count that ends on a millisecond, so
    /// that the times of its frames are those of the clip's.
    pub fn stretch(self) -> u32 {
        let is_whole =
            |count: &u32| (u64::from(*count) * self.den_ms()).is_multiple_of(u64::from(self.num));
        (STRETCH..=2 * STRETCH).find(is_whole).unwrap_or(STRETCH)
    }

    /// The frame on the screen at `at`. A quarter of a frame early still counts: a clip's times
    /// are rounded.
    pub fn at(self, at: TimeSpan) -> u64 {
        let hns = u128::try_from(at.as_hns()).unwrap_or(0);
        let whole = u128::from(self.den) * 10_000_000;
        let frame = (4 * hns * u128::from(self.num) + whole) / (4 * whole);
        u64::try_from(frame).unwrap_or(u64::MAX)
    }

    /// The earliest time at which [`Self::at`] says the frame `number`.
    pub fn begins(self, number: u64) -> TimeSpan {
        let whole = u128::from(self.den) * 10_000_000;
        let hns = (4 * u128::from(number)).saturating_sub(1) * whole;
        TimeSpan::from_hns(
            i64::try_from(hns.div_ceil(4 * u128::from(self.num))).unwrap_or(i64::MAX),
        )
    }

    /// Where the frame `number` stands in the clip.
    pub fn from(self, number: u64) -> Span {
        let ms = u128::from(number) * u128::from(self.den_ms()) / u128::from(self.num);
        Span(i64::try_from(ms).unwrap_or(i64::MAX))
    }

    fn den_ms(self) -> u64 {
        u64::from(self.den) * 1_000
    }
}

/// How the picture under a layer runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    Stands,
    Forward,
    Back,
}

/// Frames to ask for: the first one's number and time and how many, and which of them is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub first: u64,
    pub from: Span,
    pub count: u32,
    pub shown: Option<usize>,
}

/// What of a clip is on the screen (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub at: TimeSpan,
    pub runs: Runs,
    pub steps: Steps,
    /// The number of the last frame.
    last: u64,
    is_looping: bool,
}

impl Moment {
    /// `at` of a clip that is `length` long.
    pub fn new(at: TimeSpan, runs: Runs, steps: Steps, length: TimeSpan) -> Self {
        Self { at, runs, steps, last: steps.at(length).saturating_sub(1), is_looping: false }
    }

    /// `at` of one that begins again after `length`.
    #[must_use]
    pub fn looping(at: TimeSpan, runs: Runs, length: TimeSpan) -> Self {
        let steps = Steps { num: MOST_FRAMES, den: 1 };
        Self { is_looping: true, ..Self::new(at, runs, steps, length) }
    }

    /// The one moment, for a layer that is not drawn the same way for long enough.
    pub fn alone(&self) -> [Stretch; 1] {
        let first = self.frame_at(self.at);
        [Stretch { first, from: Span(self.at.as_hns() / 10_000), count: 1, shown: Some(0) }]
    }

    /// The number of the frame on the screen at `at`.
    pub fn frame_at(&self, at: TimeSpan) -> u64 {
        self.steps.at(at).min(self.last)
    }

    /// What to ask for, what is on the screen first (module doc).
    pub fn stretches(&self) -> Vec<Stretch> {
        if self.runs == Runs::Stands {
            return self.alone().to_vec();
        }
        let shown = self.frame_at(self.at);
        let count = self.steps.stretch();
        let length = u64::from(count);
        let (this, most) = (shown / length, self.last / length);
        let ahead = self.steps.at(AHEAD).div_ceil(length);
        let next = (1..=ahead).filter_map(|by| match (self.runs, self.is_looping) {
            (Runs::Back, false) => this.checked_sub(by),
            (Runs::Back, true) => Some((this + (most + 1) * by - by) % (most + 1)),
            (_, false) => Some(this + by).filter(|next| *next <= most),
            (_, true) => Some((this + by) % (most + 1)),
        });
        let stretch = |number: u64| Stretch {
            first: number * length,
            from: self.steps.from(number * length),
            count,
            shown: (number == this).then(|| usize::try_from(shown % length).unwrap_or(0)),
        };
        std::iter::once(this).chain(next).map(stretch).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64, runs: Runs) -> Moment {
        let steps = Steps::of(FrameRate::fps(60));
        Moment::new(TimeSpan::from_millis(ms), runs, steps, TimeSpan::from_millis(10_000))
    }

    #[test]
    fn a_layers_frames_are_the_clips_or_every_second_one_of_a_faster_clip() {
        assert_eq!(Steps::of(FrameRate::fps(60)).us(), 16_667);
        assert_eq!(Steps::of(FrameRate::fps(240)).us(), 8_334, "120 a second");
        assert_eq!(Steps::every(FrameRate::fps(240)).us(), 4_167, "an export has them all");
        assert_eq!(Steps::of(FrameRate::new(0, 0)).us(), 16_667);
        let steps = Steps::of(FrameRate::fps(60));
        // The times of a 60 fps clip, rounded down and up.
        for (frame, hns) in [(1, 166_666), (1, 166_667), (59, 9_833_333), (6000, 1_000_000_000)] {
            assert_eq!(steps.at(TimeSpan::from_hns(hns)), frame, "{hns}");
        }
    }

    #[test]
    fn a_frame_of_a_stretch_is_drawn_at_the_millisecond_the_clips_own_stands_at() {
        for fps in [30, 60, 75, 90, 120, 144, 165, 240] {
            let steps = Steps::every(FrameRate::fps(fps));
            let count = u64::from(steps.stretch());
            // The first and the last ones of half an hour, as an add-on counts them on.
            for number in (0..200).chain(u64::from(fps) * 1800..u64::from(fps) * 1800 + 200) {
                let (first, at) = (number / count * count, number % count);
                let drawn =
                    steps.from(first).0 + i64::try_from(at * u64::from(steps.us())).unwrap() / 1000;
                let own = i64::try_from(number * 1000 / u64::from(fps)).unwrap();
                assert_eq!(drawn, own, "frame {number} of {fps} a second");
            }
        }
    }

    #[test]
    fn a_frame_begins_with_the_first_time_that_shows_it() {
        for rate in [FrameRate::fps(60), FrameRate::new(144_000, 1_001), FrameRate::fps(240)] {
            let steps = Steps::of(rate);
            for number in (1..300).chain(500_000..500_300) {
                let begins = steps.begins(number);
                let before = begins - TimeSpan::from_hns(1);
                assert_eq!((steps.at(before), steps.at(begins)), (number - 1, number), "{rate:?}");
            }
            assert_eq!(steps.begins(0), TimeSpan::ZERO);
        }
    }

    #[test]
    fn a_clip_that_plays_asks_for_the_stretch_it_is_in_and_the_next_ones() {
        let asked = |moment: Moment| {
            let all = moment.stretches();
            assert!(all[1..].iter().all(|own| own.shown.is_none()));
            let from: Vec<i64> = all.iter().map(|own| own.from.0).collect();
            (from, all[0].shown)
        };
        assert_eq!(asked(at(800, Runs::Forward)), (vec![500, 1_000, 1_500, 2_000], Some(18)));
        assert_eq!(asked(at(800, Runs::Back)), (vec![500, 0], Some(18)), "none before the start");
        assert_eq!(asked(at(9_700, Runs::Forward)).0, [9_500], "nor past the end");
    }

    #[test]
    fn a_clip_that_stands_asks_for_the_moment_it_shows() {
        let one = Stretch { first: 74, from: Span(1_234), count: 1, shown: Some(0) };
        assert_eq!(at(1_234, Runs::Stands).stretches(), [one]);
    }

    #[test]
    fn what_begins_again_has_its_first_stretch_after_its_last() {
        let period = TimeSpan::from_millis(4_000);
        let near = Moment::looping(TimeSpan::from_millis(3_900), Runs::Forward, period);
        let from: Vec<i64> = near.stretches().iter().map(|own| own.from.0).collect();
        assert_eq!(from, [3_750, 0, 250, 500, 750, 1_000, 1_250]);
    }
}
