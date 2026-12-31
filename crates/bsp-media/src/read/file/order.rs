//! The frames of a video whose file stores them in another order than they are shown in ([`Order`]).
//! The recorder writes none; other programs do, since a frame that predicts from both sides is
//! smaller.
//!
//! - **`Track::samples` is in the order shown** for every video, so a frame's number, its time and its
//!   neighbours mean the same everywhere. This module says what has to be decoded for one.
//! - **What a frame needs** ([`Order::of_frame`]): every sample stored up to its own that no frame before
//!   it needed. That may be several, or none when the frame came along with one before it. So whoever
//!   reads the frames one after the other from a keyframe on hands the decoder each sample once, in
//!   the order it wants, and gets one picture back each time. Each sample says whose it is, so the
//!   decoder can tell whether the picture it gives is that frame's.
//! - **A keyframe that others lead** (an open group): frames shown before it are stored behind it and
//!   need the group before. Going on to it from there they come first; starting at it they are left
//!   out, with its own sample alone ([`super::Mp4File::read_start`]), and the frame after it needs none
//!   of them.
//! - **A keyframe is a place to start** only when all that is shown after it is stored after it and after
//!   those that lead it. One that breaks this counts as an ordinary frame.
//! - **No decoder holds more than [`MOST`] pictures**, so no frame needs more at once.
//! - **A table is one of three**: in the order shown, in another one, or broken, with two frames at once
//!   or one that needs more than a decoder holds. A broken one fails the file as it opens: every search
//!   for a time goes by frames whose times rise, and would find a wrong one.

#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::ops::Range;

use crate::error::{MediaError, Result};
use crate::read::SampleInfo;

/// The pictures a decoder of H.264 or HEVC keeps at most (H.264 A.3.1, H.265 A.4.2), and the one it
/// decodes.
const MOST: u32 = 17;

/// The bytes of one stored sample, and which frame it is in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    pub offset: u64,
    pub size: u32,
    pub frame: u32,
}

/// What lies where (module doc). It holds 16 bytes a sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    /// The samples in the order they are stored and decoded.
    stored: Vec<Stored>,
    /// For each frame how many of them it and the frames before it need.
    needed: Vec<u32>,
}

impl Order {
    /// Puts `samples`, in the order of the file, into the order they are shown in and says how they
    /// were; `None` when they are in it already. A broken table is an error (module doc).
    pub(crate) fn of(samples: &mut [SampleInfo]) -> Result<Option<Self>> {
        if samples.is_sorted_by(|before, after| before.pts < after.pts) {
            return Ok(None);
        }
        let mut placed: Vec<(SampleInfo, u32)> = samples.iter().copied().zip(0..).collect();
        placed.sort_by_key(|(sample, _)| sample.pts);
        if !placed.is_sorted_by(|(before, _), (after, _)| before.pts < after.pts) {
            return Err(MediaError::Malformed("video with two pictures at once"));
        }
        let own = |s: &SampleInfo| Stored { offset: s.offset, size: s.size, frame: 0 };
        let mut stored: Vec<Stored> = samples.iter().map(own).collect();
        for (frame, (_, place)) in (0..).zip(&placed) {
            if let Some(stored) = stored.get_mut(*place as usize) {
                stored.frame = frame;
            }
        }
        let mut most = 0;
        let needed: Vec<u32> = placed
            .iter()
            .map(|(_, place)| {
                most = most.max(place + 1);
                most
            })
            .collect();
        let steps = needed.iter().zip(std::iter::once(&0).chain(&needed));
        if steps.into_iter().any(|(own, before)| own - before > MOST) {
            return Err(MediaError::Malformed("video whose pictures are stored too far apart"));
        }
        // From the last frame on: the first place of all that is shown after a frame.
        let mut after = u32::MAX;
        for ((sample, place), needed) in placed.iter_mut().zip(&needed).rev() {
            sample.keyframe &= after >= *needed;
            after = after.min(*place);
        }
        // Each frame lasts until the next one is shown; the table's durations are those of decoding.
        for (at, (own, (sample, _))) in samples.iter_mut().zip(&placed).enumerate() {
            let next = placed.get(at + 1).map(|(next, _)| next.pts - sample.pts);
            let lasts = next.and_then(|lasts| u32::try_from(lasts).ok());
            *own = SampleInfo { duration: lasts.unwrap_or(sample.duration), ..*sample };
        }
        Ok(Some(Self { stored, needed }))
    }

    /// The samples frame `frame` needs beyond those of the frames before it (module doc).
    pub(crate) fn of_frame(&self, frame: usize) -> &[Stored] {
        let to = |frame: usize| self.needed.get(frame).map_or(0, |needed| *needed as usize);
        let before = frame.checked_sub(1).map_or(0, to);
        self.stored.get(Range { start: before, end: to(frame) }).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples as they are stored, by the time they are shown at; `K` stands for a keyframe. The
    /// offset is the time.
    fn stored(shown: &str) -> Vec<SampleInfo> {
        let sample = |word: &str| {
            let pts = word.trim_start_matches('K').parse().unwrap();
            let keyframe = word.starts_with('K');
            SampleInfo { offset: u64::try_from(pts).unwrap(), size: 1, pts, duration: 1, keyframe }
        };
        shown.split(' ').map(sample).collect()
    }

    /// What each frame needs, by the time the samples are shown at. Each says which of `samples` it is.
    fn needs(order: &Order, samples: &[SampleInfo]) -> Vec<Vec<u64>> {
        let offset = |stored: &Stored| {
            assert_eq!(samples[stored.frame as usize].offset, stored.offset);
            stored.offset
        };
        let of = |frame| order.of_frame(frame).iter().map(offset).collect();
        (0..samples.len()).map(of).collect()
    }

    fn keyframes(samples: &[SampleInfo]) -> Vec<i64> {
        samples.iter().filter(|sample| sample.keyframe).map(|sample| sample.pts).collect()
    }

    #[test]
    fn frames_are_in_the_order_shown_and_each_needs_what_none_before_it_did() {
        // Two closed groups.
        let mut samples = stored("K0 6 2 4 K8 14 10 12");
        let order = Order::of(&mut samples).unwrap().unwrap();
        assert_eq!(samples.iter().map(|s| s.pts).collect::<Vec<_>>(), [0, 2, 4, 6, 8, 10, 12, 14]);
        let expected: [&[u64]; 8] = [&[0], &[6, 2], &[4], &[], &[8], &[14, 10], &[12], &[]];
        assert_eq!(needs(&order, &samples), expected);
        assert_eq!(keyframes(&samples), [0, 8]);
        assert_eq!(
            samples.iter().map(|s| s.duration).collect::<Vec<_>>(),
            [2, 2, 2, 2, 2, 2, 2, 1]
        );
    }

    #[test]
    fn samples_are_in_the_order_shown_in_another_one_or_broken() {
        let back = |from| (1..=from).rev().fold("K0".to_owned(), |all, at| format!("{all} {at}"));
        let (far, too_far) = (back(17), back(18));
        let mut plain = stored("K0 1 2 K3 4");
        assert!(matches!(Order::of(&mut plain), Ok(None)));
        assert_eq!(plain, stored("K0 1 2 K3 4"));
        assert!(matches!(Order::of(&mut stored(&far)), Ok(Some(_))), "as far as a decoder goes");
        for broken in ["K0 2 2 1", "K0 1 1 2", &too_far] {
            assert!(matches!(Order::of(&mut stored(broken)), Err(MediaError::Malformed(_))));
        }
    }

    #[test]
    fn a_keyframe_is_a_place_to_start_only_when_all_after_it_is_stored_after_it() {
        // An open group: 5 and 6 lead the keyframe 8 and need the 4 before it.
        let mut samples = stored("K0 4 2 K8 5 6 12 10");
        let order = Order::of(&mut samples).unwrap().unwrap();
        let expected: [&[u64]; 8] = [&[0], &[4, 2], &[], &[8, 5], &[6], &[], &[12, 10], &[]];
        assert_eq!(needs(&order, &samples), expected);
        // From the keyframe on: its own sample, then what stands above for the two after it.
        assert_eq!(keyframes(&samples), [0, 8]);
        for (stored_so, starts) in [
            ("K0 4 K8 12 5 6", &[0][..]),
            ("K0 12 4 K8 14", &[0]),
            ("K0 4 K8 12 6 K16 14 20", &[0, 16]),
        ] {
            let mut samples = stored(stored_so);
            Order::of(&mut samples).unwrap();
            assert_eq!(keyframes(&samples), starts, "{stored_so}");
        }
    }
}
