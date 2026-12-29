//! What the player and an export ask an add-on's layer for, and where a drawing stands: both ask in
//! the same words, so an export shows what the player showed.
//!
//! - **Frames** ([`Steps`]) are counted from the clip's start, at most [`MOST_FRAMES`] a second.
//!   They are asked for in stretches of [`STRETCH`] that start at a multiple of it.
//! - **The size** ([`size_for`]) is a picture [`HIGH`] points high, whatever the clip or the window.
//! - **The place** ([`stand`]): a drawing as large as the picture covers it. A smaller one stands
//!   where the user put it, else where the add-on said ([`Contribution::stands`]).

use backspin_contract::clip::{ClipId, Span};
use backspin_contract::drawing::Drawing;
use backspin_contract::link::About;
use backspin_contract::place::Contribution;
use bsp_model::clip::overlay::Place;
use bsp_model::time::TimeSpan;
use bsp_model::units::FrameRate;
use egui::{Rect, Vec2};
use ui_overlay::rules::{self, Extent};

pub use ui_overlay::rules::part_rect;

/// The height of the picture a layer is painted for, in its points.
const HIGH: f32 = 1080.0;
/// The frames of a stretch: half a second at the most frames.
pub const STRETCH: u32 = 30;
/// The most frames of a layer per second; a faster clip shows each for two of its own or more.
const MOST_FRAMES: u32 = 60;

/// The frames of a layer, counted from the clip's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Steps {
    /// The length of one, in microseconds.
    us: u32,
}

impl Steps {
    /// Those for a clip of `rate`: its own frames, or every second, third.. of a faster one.
    pub fn of(rate: FrameRate) -> Self {
        let every = rate.rounded().div_ceil(MOST_FRAMES).max(1);
        let us = rate.frame_duration().as_hns() / 10 * i64::from(every);
        let us = u32::try_from(us).ok().filter(|us| *us > 0);
        Self { us: us.unwrap_or(1_000_000 / MOST_FRAMES) }
    }

    pub const fn us(self) -> u32 {
        self.us
    }

    /// The frame on the screen at `at`. A quarter of a frame early still counts: a clip's times
    /// are rounded.
    pub fn at(self, at: TimeSpan) -> u64 {
        let us = u64::try_from(at.as_hns() / 10).unwrap_or(0);
        (us + u64::from(self.us / 4)) / u64::from(self.us)
    }

    /// What to ask for `count` frames of `clip` from `first` on, on a picture of `size`.
    pub fn about(self, clip: ClipId, size: [u32; 2], (first, count): (u64, u32)) -> About {
        let from = Span(i64::try_from(first * u64::from(self.us) / 1000).unwrap_or(i64::MAX));
        About::Frames { clip, size, from, step_us: self.us, count }
    }
}

/// The size a layer is painted for on a picture of `width` by `height` pixels.
pub fn size_for((width, height): (u32, u32)) -> [u32; 2] {
    let aspect = f64::from(width.max(1)) / f64::from(height.max(1));
    let across = (f64::from(HIGH) * aspect).round().clamp(1.0, 16_384.0);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped above")]
    let size = [across as u32, HIGH as u32];
    size
}

/// The place of `drawing` on `picture`, painted for one of `size`, with the user's `kept` place;
/// `None` for one that covers the picture (module doc).
pub fn stand(
    (added, drawing): (&Contribution, &Drawing),
    size: [u32; 2],
    kept: Option<Place>,
    picture: Rect,
) -> Option<(Place, Extent)> {
    let own = Vec2::from(drawing.size);
    #[expect(clippy::cast_precision_loss, reason = "at most 16,384")]
    let whole = Vec2::from(size.map(|side| side as f32));
    if own.x >= whole.x && own.y >= whole.y {
        return None;
    }
    let extent = Extent::layer(own, whole);
    let stands = added.stands.unwrap_or([0.5, 0.5]);
    Some((kept.unwrap_or_else(|| rules::standing(stands, extent, picture)), extent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layers_frames_are_the_clips_or_every_second_one_of_a_faster_clip() {
        assert_eq!(Steps::of(FrameRate::fps(60)).us, 16_666);
        assert_eq!(Steps::of(FrameRate::fps(144)).us, 20_832, "48 a second");
        assert_eq!(Steps::of(FrameRate::new(0, 0)).us, 16_666);
        let steps = Steps::of(FrameRate::fps(60));
        // The times of a 60 fps clip, rounded down and up.
        for (frame, hns) in [(1, 166_666), (1, 166_667), (59, 9_833_333), (6000, 1_000_000_000)] {
            assert_eq!(steps.at(TimeSpan::from_hns(hns)), frame, "{hns}");
        }
    }
}
