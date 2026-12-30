//! What a video made of parts of several clips looks like: one codec, one picture, one frame rate
//! and one bitrate for all of it.
//!
//! - **Codec, picture and rate** are those most of the video's time has, each for itself; of two
//!   with the same share the larger picture and the higher rate. So an evening's clips keep the
//!   shape they were recorded in, and one old clip in between changes nothing.
//! - **The bitrate** is the highest a part has, counted down for a part that spends it on more
//!   pixels a second than the new video has: every part gets what it had, about.

use std::cmp::Reverse;

use bsp_model::clip::VideoCodec;
use bsp_model::settings::RateControl;
use bsp_model::time::TimeSpan;
use bsp_model::units::{Bitrate, FrameRate, FrameSize};

use crate::export::pass::encode::Stream;
use crate::export::source::Clip;

/// The shape of the new video (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub codec: VideoCodec,
    pub size: FrameSize,
    pub frame_rate: FrameRate,
    pub bitrate: Bitrate,
}

/// What one part brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Has {
    shape: Shape,
    length: TimeSpan,
}

fn area(size: FrameSize) -> u64 {
    u64::from(size.width) * u64::from(size.height)
}

/// Frames in a thousand seconds: rates to compare and to multiply with.
fn pace(rate: FrameRate) -> u64 {
    u64::from(rate.num) * 1_000 / u64::from(rate.den.max(1))
}

impl Shape {
    /// The shape of a video of these parts; `None` without one.
    pub(super) fn of(clips: &[&Clip]) -> Option<Self> {
        let has = |clip: &&Clip| Has {
            shape: Self {
                codec: clip.spec.config.codec(),
                size: clip.size(),
                frame_rate: clip.spec.frame_rate,
                bitrate: clip.bitrate(),
            },
            length: clip.length(),
        };
        Self::most(&clips.iter().map(has).collect::<Vec<_>>())
    }

    fn most(parts: &[Has]) -> Option<Self> {
        let codec = longest(parts, |shape| shape.codec, |_| 0)?;
        let size = longest(parts, |shape| shape.size, area)?;
        let frame_rate = longest(parts, |shape| shape.frame_rate, pace)?;
        let own = u128::from(area(size)) * u128::from(pace(frame_rate));
        let bitrate = parts.iter().map(|Has { shape, .. }| {
            let spends = u128::from(area(shape.size)) * u128::from(pace(shape.frame_rate));
            let bps = u128::from(shape.bitrate.as_bps());
            if spends > own { bps * own / spends } else { bps }
        });
        let bitrate = u32::try_from(bitrate.max()?).unwrap_or(u32::MAX).max(1);
        Some(Self { codec, size, frame_rate, bitrate: Bitrate::from_bps(bitrate) })
    }

    /// The whole frames nearest to `length`.
    pub(super) fn frames_in(&self, length: TimeSpan) -> usize {
        let second = i128::from(TimeSpan::from_secs(1).as_hns()) * i128::from(self.frame_rate.den);
        let frames = i128::from(length.as_hns().max(0)) * i128::from(self.frame_rate.num);
        usize::try_from((frames + second / 2) / second.max(1)).unwrap_or(0)
    }

    pub(super) const fn stream(&self) -> Stream {
        Stream {
            codec: self.codec,
            width: self.size.width,
            height: self.size.height,
            frame_rate: self.frame_rate,
            rate: RateControl::Bitrate(self.bitrate),
        }
    }
}

/// The value of `of` that most of the parts' time has; of equals the one `more` ranks higher.
fn longest<T: Copy + PartialEq>(
    parts: &[Has],
    of: impl Fn(&Shape) -> T,
    more: impl Fn(T) -> u64,
) -> Option<T> {
    let time = |value: T| {
        let same = parts.iter().filter(|part| of(&part.shape) == value);
        same.map(|part| part.length.as_hns()).sum::<i64>()
    };
    let values = parts.iter().map(|part| of(&part.shape));
    values.min_by_key(|value| Reverse((time(*value), more(*value))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(size: (u32, u32), fps: u32, mbps: u32, secs: i64) -> Has {
        let shape = Shape {
            codec: if fps == 144 { VideoCodec::Av1 } else { VideoCodec::Hevc },
            size: FrameSize::new(size.0, size.1),
            frame_rate: FrameRate::fps(fps),
            bitrate: Bitrate::from_mbps(mbps),
        };
        Has { shape, length: TimeSpan::from_secs(secs) }
    }

    #[test]
    fn the_new_video_has_the_shape_most_of_its_time_has() {
        let (small, large) = ((1920, 1080), (2560, 1440));
        // Two short parts at 1440p outlast one of 1080p, whose rate and codec are the third's too.
        let parts = [part(small, 60, 20, 9), part(large, 144, 50, 5), part(large, 60, 30, 6)];
        let shape = Shape::most(&parts).unwrap();
        let wanted = (FrameSize::new(2560, 1440), FrameRate::fps(60), VideoCodec::Hevc);
        assert_eq!((shape.size, shape.frame_rate, shape.codec), wanted);
        // 50 Mbit/s for 144 frames are 20.8 for 60: the part at 30 needs the most.
        assert_eq!(shape.bitrate, Bitrate::from_mbps(30));
        // The same time each: the larger picture, the higher rate.
        let shape = Shape::most(&[part(small, 144, 20, 5), part(large, 60, 30, 5)]).unwrap();
        assert_eq!((shape.size.width, shape.frame_rate), (2560, FrameRate::fps(144)));
        assert_eq!(shape.frames_in(TimeSpan::from_millis(2_500)), 360);
        assert_eq!(Shape::most(&[]), None);
    }
}
