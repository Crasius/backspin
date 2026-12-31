//! How the threads of a download share out its pieces: each fetches a run of them ([`Run`]), and one that
//! is done takes the end of another one's run ([`Speed::takes`]).
//!
//! The connections to one target differ: some carried a fifth of what the others did \[seen in a user's
//! log of 107 clips\], and a file is there when its last piece is. So once every run is taken, a
//! connection that is done looks for the one that would be done last and takes as many pieces off its end
//! as let both end together. When only the piece in the middle is left to that one, and the other
//! connection has it here sooner from its start on, it takes that too, and the slow call ends.
//!
//! No piece comes twice, but for the one that is taken in its middle. What it costs is a connection: the
//! other one stops before the end of what it asked for, and what is still on the line goes to waste. So
//! nothing is taken for less than a fifth of the time ([`Speed::takes`]).

use bsp_model::time::TimeSpan;

/// Pieces in a row, by their numbers from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Run {
    /// The one that is fetched now.
    pub(super) next: u32,
    /// The one after the last.
    pub(super) end: u32,
}

impl Run {
    pub(super) const fn is_over(self) -> bool {
        self.next >= self.end
    }

    /// The pieces `missing`, those in a row together and at most `most` in one.
    pub(super) fn cut(missing: &[u32], most: u32) -> Vec<Self> {
        let mut runs: Vec<Self> = Vec::new();
        for &number in missing {
            match runs.last_mut() {
                Some(run) if run.end == number && number - run.next < most => run.end += 1,
                _ => runs.push(Self { next: number, end: number + 1 }),
            }
        }
        runs
    }
}

/// What a connection did since it asked for a run.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pace {
    /// How long ago it asked.
    pub(super) span: TimeSpan,
    /// Until the first bytes came; none came yet for `None`.
    pub(super) waited: Option<TimeSpan>,
    pub(super) came: u64,
}

/// What is left of the run of a connection.
#[derive(Clone, Copy, Debug)]
pub(super) struct Left {
    /// Bytes of the piece it fetches now.
    pub(super) now: u64,
    /// Whole pieces behind that one.
    pub(super) behind: u32,
}

/// What a connection that is done is good for, from its last run. In units of 100 ns.
#[derive(Clone, Copy, Debug)]
pub(super) struct Speed {
    /// From its request to the first bytes.
    waits: u128,
    /// For a piece of `len` bytes.
    piece: u128,
    len: u128,
}

impl Speed {
    /// The speed of a connection that did `own`, for pieces of `len` bytes; none when nothing came.
    pub(super) fn of(own: Pace, len: u64) -> Option<Self> {
        let (span, waits, len) = (hns(own.span), hns(own.waited?), u128::from(len.max(1)));
        let piece = span.saturating_sub(waits) * len / u128::from(own.came.max(1));
        Some(Self { waits, piece, len })
    }

    /// How many pieces off the end of the run of `other` this connection takes, so that both are done
    /// together; all that is `left`, with the piece that is fetched now, when that is there sooner so.
    /// `None` when it is not worth it. With it how long the other one would take alone.
    ///
    /// Our own bound: a fifth of that time has to be won.
    pub(super) fn takes(self, other: Pace, left: Left) -> Option<(u128, u32)> {
        // As if the other one had brought one more piece, at this one's speed: one that just began says
        // little yet.
        let took = hns(other.span).saturating_sub(self.waits) + self.piece;
        let theirs = (took * self.len / (u128::from(other.came) + self.len)).max(1);
        let alone = theirs * (u128::from(left.now) + u128::from(left.behind) * self.len) / self.len;
        let pair = theirs + self.piece;
        let both = (alone.saturating_sub(self.waits) + pair / 2) / pair;
        let pieces = u32::try_from(both).unwrap_or(u32::MAX).min(left.behind);
        let own = |pieces: u32| self.waits + u128::from(pieces) * self.piece;
        let (pieces, then) = if pieces == 0 {
            (left.behind + 1, own(left.behind + 1))
        } else {
            (pieces, own(pieces).max(alone - u128::from(pieces) * theirs))
        };
        (then * 5 <= alone * 4).then_some((alone, pieces))
    }
}

fn hns(span: TimeSpan) -> u128 {
    u128::try_from(span.as_hns()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEN: u64 = 1000;

    fn pace(millis: i64, came: u64) -> Pace {
        let span = TimeSpan::from_millis(millis);
        Pace { span, waited: Some(TimeSpan::from_millis(100)), came }
    }

    #[test]
    fn a_run_holds_what_is_missing_in_a_row_and_no_more_than_said() {
        let run = |next, end| Run { next, end };
        assert_eq!(Run::cut(&[1, 2, 3, 4, 5], 2), [run(1, 3), run(3, 5), run(5, 6)]);
        assert_eq!(Run::cut(&[2, 3, 7], 9), [run(2, 4), run(7, 8)]);
        assert_eq!(Run::cut(&[], 9), []);
    }

    /// A connection that waits 0.1 s for an answer and brings a piece a second.
    #[test]
    fn a_connection_takes_what_lets_both_end_together() {
        let own = Speed::of(pace(4100, 4 * LEN), LEN).unwrap();
        let takes = |other, now, behind| {
            own.takes(other, Left { now, behind })
                .map(|(alone, pieces)| (alone / 1_000_000, pieces))
        };
        // As fast as this one, with eight pieces to go: half of them.
        assert_eq!(takes(pace(4100, 4 * LEN), LEN, 7), Some((80, 4)));
        // It just began: nothing says that it is slow.
        assert_eq!(takes(Pace { waited: None, ..pace(0, 0) }, LEN, 7), Some((80, 4)));
        // Four times as slow: it keeps two of ten.
        assert_eq!(takes(pace(23_100, 5 * LEN), LEN, 9), Some((400, 8)));
        // It stands still: all of its pieces but the one it asked for, and then that one.
        let still = Pace { waited: None, ..pace(20_100, 0) };
        assert_eq!(takes(still, LEN, 3), Some((840, 3)));
        assert_eq!(takes(still, LEN, 0), Some((210, 1)));
        // As fast as this one and nearly there.
        assert_eq!(takes(pace(4100, 4 * LEN), LEN, 0), None);
        // Slower, and still there sooner than a new request.
        assert_eq!(takes(pace(8100, 4 * LEN), LEN / 2, 0), None);
    }

    #[test]
    fn a_connection_that_brought_nothing_is_good_for_nothing() {
        assert!(Speed::of(Pace { waited: None, ..pace(5000, 0) }, LEN).is_none());
        // All of it came at once: nothing divides by its time.
        let own = Speed::of(pace(100, LEN), LEN).unwrap();
        let other = Pace { waited: None, ..pace(0, 0) };
        assert_eq!(own.takes(other, Left { now: LEN, behind: 3 }), None);
    }
}
