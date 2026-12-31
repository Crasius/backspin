//! How fast a move is, what is left of it and how long it took ([`Tally`]), from how far it was at each
//! moment it was asked. Pure: the caller hands in the time.

use std::collections::VecDeque;

use bsp_model::time::{TimeSpan, Timestamp};

/// What the speed is taken over (our own): short, so it is the speed now.
const NOW: TimeSpan = TimeSpan::from_secs(5);
/// What the time left is taken over (our own): long, so it does not jump with each clip.
const WHILE: TimeSpan = TimeSpan::from_secs(60);
/// Looks are kept this far apart at least (our own); so there are 300 of them at most.
const APART: TimeSpan = TimeSpan::from_millis(200);

/// How far a move was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    at: Timestamp,
    bytes: u64,
    clips: u64,
}

/// The looks at a move (module doc).
#[derive(Debug, Default)]
pub(super) struct Tally {
    first: Option<Look>,
    /// The last ones.
    looks: VecDeque<Look>,
}

impl Tally {
    /// So many bytes and clips are done at `at`.
    pub(super) fn note(&mut self, at: Timestamp, (bytes, clips): (u64, u64)) {
        let now = Look { at, bytes, clips };
        self.first.get_or_insert(now);
        // The first one stays: the time is counted from it.
        let looks = &mut self.looks;
        if looks.len() > 1 && looks.back().is_some_and(|last| at.since(last.at) < APART) {
            looks.pop_back();
        }
        looks.push_back(now);
        while looks.get(1).is_some_and(|second| at.since(second.at) >= WHILE) {
            looks.pop_front();
        }
    }

    /// How long the move took until now; `None` for one that went on where an earlier run ended, of whose
    /// time nobody knows.
    pub(super) fn took(&self) -> Option<TimeSpan> {
        let first = self.first.filter(|look| (look.bytes, look.clips) == (0, 0))?;
        Some(self.looks.back()?.at.since(first.at))
    }

    /// Bytes a second now.
    pub(super) fn rate(&self) -> u64 {
        self.over(NOW).map_or(0, |(bytes, _, time)| each_second(bytes, time))
    }

    /// How long so many `bytes` in so many `clips` take: as long as the slower of the two at the pace
    /// they had, for a small clip costs more than its bytes. `None` while nobody can tell.
    pub(super) fn left(&self, (bytes, clips): (u64, u64)) -> Option<TimeSpan> {
        let (done, ended, time) = self.over(WHILE)?;
        let of = |left: u64, done: u64| {
            let each = each_second(done.saturating_mul(1000), time);
            (each > 0).then(|| left.saturating_mul(1000) / each)
        };
        let seconds = of(bytes, done)?.max(of(clips, ended).unwrap_or(0));
        Some(TimeSpan::from_secs(i64::try_from(seconds).unwrap_or(i64::MAX / 10_000_000)))
    }

    /// Bytes and clips done over the last `span`, or since the first look, and that time.
    fn over(&self, span: TimeSpan) -> Option<(u64, u64, TimeSpan)> {
        let last = self.looks.back()?;
        let first = self.looks.iter().rev().find(|look| last.at.since(look.at) >= span);
        let first = first.or_else(|| self.looks.front())?;
        let time = last.at.since(first.at);
        let done = last.bytes.saturating_sub(first.bytes);
        (time > TimeSpan::ZERO).then(|| (done, last.clips.saturating_sub(first.clips), time))
    }
}

fn each_second(count: u64, time: TimeSpan) -> u64 {
    let millis = u128::try_from(time.as_millis()).unwrap_or(0).max(1);
    u64::try_from(u128::from(count) * 1000 / millis).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_hns(1) + TimeSpan::from_millis(millis)
    }

    /// The speed is that of the last seconds; the time left follows the slower of bytes and clips.
    #[test]
    fn the_speed_is_of_now_and_the_time_left_of_a_while() {
        let mut tally = Tally::default();
        assert_eq!((tally.rate(), tally.left((MB, 1))), (0, None));
        tally.note(at(0), (0, 0));
        // 10 MB and a clip each second, then 2 MB a second.
        for second in 1..=20 {
            let done = if second <= 10 { 10 * second } else { 100 + 2 * (second - 10) };
            for part in 0..5 {
                let millis = i64::try_from(second * 1000 + part * 10).unwrap();
                tally.note(at(millis), (done * MB, second));
            }
        }
        assert_eq!(tally.rate() / MB, 2);
        // 120 MB in 20 s and a clip a second.
        assert_eq!(tally.left((60 * MB, 5)).unwrap().as_millis() / 1000, 10);
        assert_eq!(tally.left((60 * MB, 40)).unwrap().as_millis() / 1000, 40);
        assert_eq!(tally.looks.len(), 21, "looks close together are one");
        assert_eq!(tally.took(), Some(TimeSpan::from_millis(20_040)), "from the first look on");
    }

    /// Nothing moves: no speed, and no time that would grow without end.
    #[test]
    fn a_line_that_stands_still_has_no_time_left() {
        let mut tally = Tally::default();
        for second in 0..200 {
            tally.note(at(second * 1000), (MB, 1));
        }
        assert_eq!((tally.rate(), tally.left((MB, 1))), (0, None));
        assert!(tally.looks.len() <= 62, "{}", tally.looks.len());
        assert_eq!(tally.took(), None, "it went on from an earlier run");
    }
}
