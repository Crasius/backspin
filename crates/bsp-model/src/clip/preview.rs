//! The pieces of a clip that the library's hover preview plays (General > Library "Preview on
//! hover: Moments"): only the moments, cut hard, muted, in a loop.
//!
//! - **Per moment** 1.5 s before and 1.0 s after its marker ([`BEFORE`], [`AFTER`]), inside the
//!   part of the clip that plays (the library passes the whole file).
//! - **Close moments merge**: a moment less than [`MERGE_GAP`] (3 s) after the one before joins
//!   that moment's piece, so a double kill plays as one piece.
//! - **No moments** in the part that plays: three evenly spaced pieces of [`FALLBACK_PIECE`]
//!   (2 s), each in the middle of a third; a part shorter than three of them plays whole.
//! - At most [`MAX_PIECES`] pieces (our own cap: one 4 px bar each fits the 390 px overlay).
//!
//! The moments are the clip's markers, the same data as the player's markers and its Moments
//! list: every marker but a streak's count, which stands at the time of the kill it counted and
//! is no moment of its own (`super::kinds::is_moment`). Pure, so the library's hover state and
//! its bars ("Kill, 3 of 5", "Preview 0:06 of 0:12") come from one tested function.

use crate::clip::kinds::{self, MarkerKind};
use crate::clip::{ClipMarker, Trim};
use crate::time::TimeSpan;

/// Played before each moment.
pub const BEFORE: TimeSpan = TimeSpan::from_millis(1500);
/// Played after each moment.
pub const AFTER: TimeSpan = TimeSpan::from_millis(1000);
/// Moments closer than this play as one piece.
pub const MERGE_GAP: TimeSpan = TimeSpan::from_secs(3);
/// The length of each piece of a clip without moments.
pub const FALLBACK_PIECE: TimeSpan = TimeSpan::from_secs(2);
/// The most pieces one preview plays (module doc).
pub const MAX_PIECES: usize = 12;

/// One piece of the preview, as offsets from the clip's first frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewPiece {
    pub start: TimeSpan,
    pub end: TimeSpan,
    /// The place of the piece's first moment among the clip's markers, by which a surface names
    /// the piece (`super::kinds::label_of`); `None` for the pieces of a clip without moments.
    /// A place and no text, so the library copies its pieces every frame without allocating
    /// per piece.
    pub moment: Option<usize>,
    /// How many moments the piece holds.
    pub moments: usize,
}

impl PreviewPiece {
    pub fn length(&self) -> TimeSpan {
        self.end - self.start
    }
}

/// The pieces of a clip whose markers are `markers`, of the kinds `kinds`, and whose playing
/// part is `range` (module doc), in time order.
pub fn hover_pieces(
    markers: &[ClipMarker],
    kinds: &[MarkerKind],
    range: Trim,
) -> Vec<PreviewPiece> {
    if range.end <= range.start {
        return Vec::new();
    }
    let mut times: Vec<(TimeSpan, usize)> = markers
        .iter()
        .enumerate()
        .filter(|(_, marker)| marker.at >= range.start && marker.at <= range.end)
        .filter(|(_, marker)| kinds::is_moment(kinds, &marker.kind))
        .map(|(place, marker)| (marker.at, place))
        .collect();
    times.sort_by_key(|(at, _)| *at);
    if times.is_empty() {
        return fallback(range);
    }
    let mut pieces: Vec<PreviewPiece> = Vec::new();
    let mut last_moment = TimeSpan::ZERO;
    for (at, place) in times {
        let end = (at + AFTER).min(range.end);
        let joins = pieces.last().is_some() && at - last_moment < MERGE_GAP;
        last_moment = at;
        if let Some(piece) = pieces.last_mut().filter(|_| joins) {
            piece.end = piece.end.max(end);
            piece.moments += 1;
            continue;
        }
        if pieces.len() == MAX_PIECES {
            break;
        }
        let start = (at - BEFORE).max(range.start);
        pieces.push(PreviewPiece { start, end, moment: Some(place), moments: 1 });
    }
    pieces
}

/// Three evenly spaced pieces, or the whole part when it is too short for them (module doc).
fn fallback(range: Trim) -> Vec<PreviewPiece> {
    let length = range.end - range.start;
    if length < FALLBACK_PIECE.mul(3) {
        return vec![PreviewPiece { start: range.start, end: range.end, moment: None, moments: 0 }];
    }
    let third = TimeSpan::from_hns(length.as_hns() / 3);
    let inset = TimeSpan::from_hns((third - FALLBACK_PIECE).as_hns() / 2);
    (0..3)
        .map(|n| {
            let start = range.start + third.mul(n) + inset;
            PreviewPiece { start, end: start + FALLBACK_PIECE, moment: None, moments: 0 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::test_markers::valued;

    fn ms(ms: i64) -> TimeSpan {
        TimeSpan::from_millis(ms)
    }

    fn at(ms_at: i64, kind: &str) -> ClipMarker {
        ClipMarker { at: ms(ms_at), ..crate::clip::test_markers::marker(kind) }
    }

    fn kill(ms_at: i64) -> ClipMarker {
        at(ms_at, "kill")
    }

    fn whole(secs: i64) -> Trim {
        Trim { start: TimeSpan::ZERO, end: TimeSpan::from_secs(secs) }
    }

    /// The pieces of `markers`, described as an older file's markers read.
    fn pieces(markers: &[ClipMarker], range: Trim) -> Vec<PreviewPiece> {
        hover_pieces(markers, &kinds::describe(markers, &[]), range)
    }

    fn spans(pieces: &[PreviewPiece]) -> Vec<(i64, i64, usize)> {
        pieces.iter().map(|p| (p.start.as_millis(), p.end.as_millis(), p.moments)).collect()
    }

    #[test]
    fn each_moment_plays_from_one_and_a_half_seconds_before_to_one_second_after() {
        let markers = [kill(12_000), at(17_000, "headshot"), kill(26_000)];
        let pieces = pieces(&markers, whole(45));
        assert_eq!(spans(&pieces), [(10_500, 13_000, 1), (15_500, 18_000, 1), (24_500, 27_000, 1)]);
        assert_eq!(pieces[1].moment, Some(1), "the headshot's place among the markers");
        assert_eq!(pieces[0].length(), ms(2500));
    }

    #[test]
    fn moments_under_three_seconds_apart_merge_and_a_chain_keeps_merging() {
        let markers = [kill(10_000), kill(12_999), kill(15_500), kill(18_500)];
        assert_eq!(spans(&pieces(&markers, whole(60))), [(8_500, 16_500, 3), (17_000, 19_500, 1)]);
        let unsorted = [kill(18_500), kill(10_000), kill(15_500), kill(12_999)];
        let first = pieces(&unsorted, whole(60));
        assert_eq!(spans(&first), spans(&pieces(&markers, whole(60))), "order");
        assert_eq!(first[0].moment, Some(1), "the earliest moment's place, not the first's");
        let exactly = [kill(10_000), kill(13_000)];
        assert_eq!(pieces(&exactly, whole(60)).len(), 2, "3 s apart is not under 3 s");
    }

    #[test]
    fn pieces_stay_inside_the_playing_part_and_moments_outside_it_do_not_count() {
        let markers = [kill(500), kill(29_800), kill(40_000)];
        assert_eq!(spans(&pieces(&markers, whole(30))), [(0, 1_500, 1), (28_300, 30_000, 1)]);
        let trimmed = Trim { start: ms(5_000), end: ms(20_000) };
        let inside = [kill(1_000), kill(5_500), kill(25_000)];
        assert_eq!(spans(&pieces(&inside, trimmed)), [(5_000, 6_500, 1)]);
        assert_eq!(pieces(&inside, Trim { start: ms(9), end: ms(9) }), []);
    }

    #[test]
    fn a_clip_without_moments_plays_three_even_pieces_or_whole_when_short() {
        let none = pieces(&[], whole(12));
        assert_eq!(spans(&none), [(1_000, 3_000, 0), (5_000, 7_000, 0), (9_000, 11_000, 0)]);
        assert!(none.iter().all(|p| p.moment.is_none()));
        assert_eq!(spans(&pieces(&[], whole(5))), [(0, 5_000, 0)]);
        let outside = [kill(50_000)];
        assert_eq!(pieces(&outside, whole(12)).len(), 3, "no moment inside: the fallback");
    }

    #[test]
    fn a_long_clip_full_of_moments_plays_at_most_the_cap() {
        let markers: Vec<ClipMarker> = (0..40).map(|n| kill(n * 10_000 + 2_000)).collect();
        let pieces = pieces(&markers, whole(400));
        assert_eq!(pieces.len(), MAX_PIECES);
        assert!(pieces.windows(2).all(|w| w[0].end <= w[1].start), "in order, apart");
    }

    /// A streak's count stands at its kill's time and is no moment: the piece holds one moment,
    /// and a clip that holds only counts plays as a clip without moments.
    #[test]
    fn a_streaks_count_is_no_moment_of_the_preview() {
        let double = ClipMarker { at: ms(14_000), ..valued("multi_kill", 2) };
        let markers = [kill(12_000), kill(14_000), double.clone()];
        let played = pieces(&markers, whole(45));
        assert_eq!(spans(&played), [(10_500, 15_000, 2)], "two kills, not three moments");
        assert_eq!(played[0].moment, Some(0), "the first kill, never the count");
        let only_counts = pieces(&[double], whole(12));
        assert_eq!(spans(&only_counts), [(1_000, 3_000, 0), (5_000, 7_000, 0), (9_000, 11_000, 0)]);
    }
}
