//! How many connections carry clips at once ([`Count`]), found while they go: a move, the uploads to one
//! storage and a clip that comes back.
//!
//! One connection to a bucket carried 20 to 121 Mbit/s \[measured\], and a line may give 50 Mbit/s or
//! 2.5 Gbit/s, so no number is right for all. Too few leave a fast line empty. Too many make each part
//! take minutes on a slow one: no clip ends for long, and a stop costs what was sent of them all. So
//! there are as many as the line carries parts in [`SPAN`], which is what a stop costs at most. For a clip
//! that comes back a stop costs less, and few on a slow line leave some of it to a clip that plays.
//!
//! - It begins with [`FIRST`], and gets half as many more at once while the line carries that many. Nobody
//!   asks whether they made it faster: on a line that is full they cost nothing but connections.
//! - **A quarter fewer** at once while the line does not carry as many. When it gets slower by as
//!   much, the connections are the slow ones and not the line: they come back, and for [`RESTS`] it stays
//!   so.
//!
//! A look at a count begins [`SETTLES`] after the change, once the new connections are up to speed, and
//! takes [`LOOKS`]. When not every connection was wanted then, it says nothing about the line and begins
//! anew. So does one after a rest.

use bsp_cloud::transfer::Lanes;
use bsp_model::time::{TimeSpan, Timestamp};

/// Where it begins (module doc): it fills the fastest line over connections of the middle kind.
pub(crate) const FIRST: usize = 48;
/// The bounds (our own). Two buckets of one service may be both ends of a move, and one service takes
/// 256 connections from an address \[docs: Hetzner\]: this many at each and room for the small calls.
const MOST: usize = 96;
const LEAST: usize = 8;
/// Seconds (our own; module doc): a connection of 14 Mbit/s carries a part of a big clip in it.
const SPAN: u64 = 10;
const SETTLES: TimeSpan = TimeSpan::from_millis(1000);
const LOOKS: TimeSpan = TimeSpan::from_millis(1000);
const RESTS: TimeSpan = TimeSpan::from_secs(60);

/// The count of the clips that share their lanes (module doc).
#[derive(Debug)]
pub(crate) struct Count {
    now: usize,
    /// The count and the bytes a second before fewer were tried.
    before: Option<(usize, u64)>,
    /// When the look at this count begins, and with which bytes it began.
    begins: Option<Timestamp>,
    began: Option<(Timestamp, u64)>,
}

impl Default for Count {
    fn default() -> Self {
        Self { now: FIRST, before: None, begins: None, began: None }
    }
}

impl Count {
    /// Gives `lanes` as many as the line carries: the clips on them have carried `bytes` by `now` in parts of
    /// `part` bytes.
    pub(crate) fn follow(&mut self, lanes: &Lanes, now: Timestamp, (bytes, part): (u64, u64)) {
        let cap = lanes.cap();
        // One or the other is between two parts at any moment.
        let is_wanted = lanes.taken() + cap / 8 >= cap;
        self.note(now, bytes, (part, is_wanted));
        if self.now != cap {
            tracing::debug!("The clips go on with {} connections.", self.now);
            lanes.set_cap(self.now);
        }
    }

    /// The same for connections that are all `wanted` or not.
    fn note(&mut self, now: Timestamp, bytes: u64, (part, is_wanted): (u64, bool)) {
        let begins = *self.begins.get_or_insert(now + SETTLES);
        if now < begins {
            return;
        }
        let (since, first) = *self.began.get_or_insert((now, bytes));
        if !is_wanted || bytes < first {
            (self.begins, self.began) = (None, None);
            return;
        }
        if now.since(since) < LOOKS {
            return;
        }
        let millis = u64::try_from(now.since(since).as_millis()).unwrap_or(u64::MAX).max(1);
        let rate = (bytes - first).saturating_mul(1000) / millis;
        let is_back = self.looked(rate, part.max(1));
        (self.begins, self.began) = (Some(now + if is_back { RESTS } else { SETTLES }), None);
    }

    /// The line carries `rate` bytes a second with this count. Whether it has the one before again.
    fn looked(&mut self, rate: u64, part: u64) -> bool {
        let carries = usize::try_from(rate.saturating_mul(SPAN) / part).unwrap_or(MOST);
        let carries = carries.clamp(LEAST, MOST);
        if let Some((before, was)) = self.before.take() {
            // Half way between as fast as before and as much slower as they are fewer.
            let half = u64::try_from(before + self.now).unwrap_or(u64::MAX);
            let whole = u64::try_from(before * 2).unwrap_or(u64::MAX);
            if rate.saturating_mul(whole) < was.saturating_mul(half) {
                self.now = before;
                return true;
            }
        }
        if carries > self.now {
            self.now = (self.now + self.now / 2).min(carries);
        } else if carries < self.now {
            self.before = Some((self.now, rate));
            self.now = (self.now - self.now / 4).max(carries);
        }
        false
    }
}

/// `cap` lanes for clips. The threads on them run below normal priority (PL-07).
pub(crate) fn lanes(cap: usize) -> Lanes {
    Lanes::new(cap).entering(|| {
        if let Err(error) = crate::threads::lower_thread_priority() {
            tracing::debug!("A part's thread keeps normal priority: {error}");
        }
    })
}

/// The mean of the parts of clips of these `sizes`, which are cut into ones of `part`.
pub(crate) fn mean_part(sizes: impl Iterator<Item = u64>, part: u64) -> u64 {
    let sum = |sum: (u64, u64), own: u64| (sum.0 + own, sum.1 + own.div_ceil(part.max(1)));
    let (bytes, parts) = sizes.fold((0, 0), sum);
    bytes.checked_div(parts).unwrap_or(part)
}

#[cfg(test)]
mod tests {
    use bsp_cloud::wait::StopSignal;

    use super::*;

    const PART: u64 = 16 << 20;

    /// The counts of a move over a line of `all` with `each` a connection, in Mbit/s, for so many
    /// seconds, and the least of what it could have that it had after the first two.
    fn runs(count: &mut Count, (all, each): (u64, u64), seconds: u64) -> (Vec<usize>, u64) {
        let (mut counts, mut least, mut bytes) = (vec![count.now], 100, 0);
        for step in 0..seconds * 5 {
            let rate = |count: usize| all.min(each * u64::try_from(count).unwrap());
            let now = rate(count.now);
            bytes += now * 125_000 / 5;
            let at =
                Timestamp::from_hns(1) + TimeSpan::from_millis(i64::try_from(step).unwrap() * 200);
            count.note(at, bytes, (PART, true));
            if counts.last() != Some(&count.now) {
                counts.push(count.now);
            }
            if step >= 12 {
                least = least.min(now * 100 / rate(MOST));
            }
        }
        (counts, least)
    }

    #[test]
    fn a_fast_line_over_slow_connections_gets_more_at_once() {
        for each in [30, 40, 55, 121] {
            let mut count = Count::default();
            let (counts, least) = runs(&mut count, (2500, each), 300);
            assert_eq!(counts, [48, 72, 96], "{each}");
            assert!(least >= 75, "{least} % over connections of {each}");
        }
    }

    #[test]
    fn a_slow_line_gets_few_and_is_full_all_the_time() {
        let mut count = Count::default();
        let (counts, least) = runs(&mut count, (100, 60), 300);
        assert_eq!((count.now, least), (LEAST, 100), "{counts:?}");
    }

    /// Connections so slow that a part takes longer than its span: fewer would only be slower.
    #[test]
    fn connections_that_are_slow_themselves_come_back() {
        let mut count = Count::default();
        let (counts, _) = runs(&mut count, (2500, 5), 120);
        assert_eq!(counts, [48, 36, 48, 36, 48]);
    }

    /// Clips that have too little to do at the moment say nothing about the line.
    #[test]
    fn connections_nobody_wants_change_nothing() {
        let mut count = Count::default();
        for step in 0..100 {
            let now = Timestamp::from_hns(1) + TimeSpan::from_millis(step * 200);
            count.note(now, 1000, (PART, step % 5 != 0));
        }
        assert_eq!(count.now, FIRST);
    }

    /// The lanes follow the line, and only while clips want them.
    #[test]
    fn lanes_that_are_taken_follow_a_slow_line() {
        let (lanes, stop) = (Lanes::new(FIRST), StopSignal::new());
        let at = |seconds| Timestamp::from_hns(1) + TimeSpan::from_secs(seconds);
        let mut count = Count::default();
        for second in 0..5 {
            count.follow(&lanes, at(second), (0, PART));
        }
        assert_eq!(lanes.cap(), FIRST, "nobody takes one");
        let taken: Vec<_> = (0..FIRST).filter_map(|_| lanes.take(&stop, false)).collect();
        for second in 5..8 {
            count.follow(&lanes, at(second), (0, PART));
        }
        assert_eq!((lanes.cap(), taken.len()), (36, FIRST));
    }

    #[test]
    fn the_mean_part_is_of_the_clips_that_go() {
        assert_eq!(mean_part([10, 25].into_iter(), 10), 8);
        assert_eq!(mean_part([].into_iter(), 10), 10);
    }
}
