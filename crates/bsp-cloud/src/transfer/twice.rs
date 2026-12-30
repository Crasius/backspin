//! A piece of a file that goes over a second connection, because its first one is far slower than the
//! others.
//!
//! The connections to one target differ: some carried a fifth of what the others did \[seen in a user's
//! log of 107 clips\]. A file is there when its last piece is. So once every piece is on its way, a
//! connection that brought its own takes the one that would take longest a second time, when that one is
//! far slower and this one is done with it sooner ([`Took::is_faster`]). The one that is there first
//! counts, and the other call ends ([`Cut`]). Each piece goes twice at most, and only over a lane that
//! nobody waits for: other clips' pieces go first.
//!
//! Where the line itself is full, its connections share it, and bytes that go twice take from the others.
//! They are about as fast as each other there, so nothing goes twice.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bsp_model::time::{TimeSpan, Timestamp};

use crate::target::Cut;

/// How long a connection took for a piece of so many bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Took {
    pub(super) span: TimeSpan,
    pub(super) len: u64,
}

impl Took {
    /// Whether this connection is more than twice as fast as the one that has `passed` so many of a
    /// piece's `len` bytes in `since`, and has the piece there before it; how long that one still takes.
    fn is_faster(self, since: TimeSpan, (passed, len): (u64, u64)) -> Option<u128> {
        let hns = |span: TimeSpan| u128::try_from(span.as_hns()).unwrap_or(0);
        let own = hns(self.span) * u128::from(len) / u128::from(self.len.max(1));
        let left = hns(since) * u128::from(len.saturating_sub(passed)) / u128::from(passed.max(1));
        // One that just began says nothing yet, and a little sooner is not worth the bytes.
        let is_known = hns(since) * 4 >= own;
        let is_far_slower =
            u128::from(passed) * hns(self.span) * 2 < u128::from(self.len) * hns(since);
        (is_known && is_far_slower && left * 4 > own * 5).then_some(left)
    }
}

/// The two connections a piece may go over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    First,
    Second,
}

/// A piece on its way.
#[derive(Default)]
pub(super) struct Way {
    /// Bytes of it that its first connection moved in this try.
    passed: AtomicU64,
    is_there: AtomicBool,
    first: Cut,
    second: Cut,
}

impl Way {
    /// A new try of its first connection.
    pub(super) fn begins(&self) {
        self.passed.store(0, Ordering::Relaxed);
    }

    /// This `turn` moved `bytes` more of it.
    pub(super) fn passes(&self, turn: Turn, bytes: u64) {
        if turn == Turn::First {
            self.passed.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    pub(super) fn is_there(&self) -> bool {
        self.is_there.load(Ordering::Acquire)
    }

    /// The piece is there by this `turn`; `false` when the other one had it there before.
    pub(super) fn arrives(&self, turn: Turn) -> bool {
        if self.is_there.swap(true, Ordering::AcqRel) {
            return false;
        }
        match turn {
            Turn::First => self.second.end(),
            Turn::Second => self.first.end(),
        }
        true
    }

    /// What ends the call of this `turn`.
    pub(super) const fn cut(&self, turn: Turn) -> &Cut {
        match turn {
            Turn::First => &self.first,
            Turn::Second => &self.second,
        }
    }
}

/// The pieces of a file that are on their way, by their number.
#[derive(Default)]
pub(super) struct Going(BTreeMap<u32, Piece>);

struct Piece {
    way: Arc<Way>,
    len: u64,
    /// When its first connection began with it; none while that waits for its next try.
    since: Option<Timestamp>,
    /// It went a second time.
    is_twice: bool,
}

impl Going {
    /// A try of piece `number`, `len` bytes, begins at `since` on its first connection; none when it ended
    /// and the next one waits.
    pub(super) fn goes(
        &mut self,
        (number, len): (u32, u64),
        since: Option<Timestamp>,
        way: &Arc<Way>,
    ) {
        let new = || Piece { way: Arc::clone(way), len, since, is_twice: false };
        self.0.entry(number).or_insert_with(new).since = since;
    }

    pub(super) fn is_there(&mut self, number: u32) {
        self.0.remove(&number);
    }

    /// The piece to take a second time on a connection that just `took` that long for one (module doc).
    /// Each is said once.
    pub(super) fn slowest(&mut self, now: Timestamp, took: Took) -> Option<(u32, Arc<Way>)> {
        let left = |own: &Piece| {
            let since = own.since.filter(|_| !own.is_twice)?;
            let passed = own.way.passed.load(Ordering::Relaxed);
            took.is_faster(now.since(since), (passed, own.len))
        };
        let each = self.0.iter().filter_map(|(number, own)| Some((left(own)?, *number)));
        let (_, number) = each.max()?;
        let own = self.0.get_mut(&number)?;
        own.is_twice = true;
        Some((number, Arc::clone(&own.way)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our own bounds: twice as fast, done a quarter sooner, and only against one that had a quarter of
    /// the time.
    #[test]
    fn a_connection_is_faster_only_by_enough_and_once_the_other_one_had_its_time() {
        const LEN: u64 = 1000;
        let secs = TimeSpan::from_secs;
        let took = Took { span: secs(4), len: LEN };
        let in_secs = |hns: u128| hns / 10_000_000;
        // A quarter of the piece is there: the rest takes three times as long again.
        let left = |since, passed| took.is_faster(secs(since), (passed, LEN)).map(in_secs);
        assert_eq!(left(3, 250), Some(9));
        assert_eq!(left(2, 250), None, "half as fast: they may share a line that is full");
        assert_eq!(left(12, 750), None, "it is there as soon as a second one");
        assert_eq!(left(18, 750), Some(6));
        assert_eq!(left(1, 0), Some(1000), "it stands still");
        assert_eq!(took.is_faster(TimeSpan::from_millis(999), (0, LEN)), None, "it just began");
        assert_eq!(left(60, LEN), None, "all of it went, the answer is on its way");
        let half = took.is_faster(secs(1), (10, LEN / 2)).map(in_secs);
        assert_eq!(half, Some(49), "a shorter piece takes this one shorter too");
    }

    #[test]
    fn a_piece_goes_twice_at_most_however_many_connections_are_done() {
        let (way, mut going) = (Arc::default(), Going::default());
        going.goes((7, 1000), Some(Timestamp::from_hns(0)), &way);
        let now = Timestamp::from_hns(TimeSpan::from_secs(60).as_hns());
        let took = Took { span: TimeSpan::from_secs(1), len: 1000 };
        let mut slowest = || going.slowest(now, took).map(|(number, _)| number);
        assert_eq!([slowest(), slowest()], [Some(7), None]);
        // Its first connection failed and tries again.
        going.goes((7, 1000), Some(Timestamp::from_hns(0)), &way);
        assert!(going.slowest(now, took).is_none());
    }
}
