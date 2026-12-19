//! The block arithmetic of a stream and the choice of the next block to fetch, pure.
//!
//! An object of `len` bytes is cut into blocks of `block` bytes, the last one shorter. A fetch
//! lane asks [`next_job`] what to fetch: a block of the span a reader waits for, else a block
//! of the span a read ahead asked for, else the first missing block of the window ahead of the
//! reader, else the first missing block of the rest of the clip, else nothing. A block another
//! lane fetches is never chosen twice.
//!
//! # In order
//! So the lanes of a stream that fetches the whole clip hold the next missing blocks after the
//! read position, one each, in order: the held part grows from the position to the clip's end
//! as one run, and then from the clip's start up to the position. A seek moves the position
//! and with it the next block; what flies is not dropped. The blocks of one hand-out land in
//! any order, though, so the map of what is held is ragged at its front for as long as a
//! request takes. [`lands_early`] names a block that landed before one handed out ahead of it:
//! the stream leaves it out of the map it shows until the earlier one is there, so the band
//! the user sees grows as one band and not in pieces (otherwise parts of the future buffer
//! with a gap to what was buffered).
//!
//! # Runs
//! One ranged request brings a run of blocks, not one block: a storage counts, bills
//! and caps its downloads by the request, and a request's wait is paid once a run. A block a
//! reader waits for is still a request of its own, so a seek's first bytes come as soon as
//! they did. What nobody waits for is taken as the missing blocks in a row from the chosen
//! one, as many as the block lies ahead of the read position and at most [`Runs::most`]: one
//! block right at the position, then two, four, eight and so on, so the blocks the playhead
//! reaches next land in the time of a small request and the rest of the clip comes in a few
//! large ones. What lies before the position is taken in full runs.
//!
//! [`ahead_lanes`] is how many lanes may fetch what nobody waits for: enough to bring
//! [`AHEAD_PACE`](super::AHEAD_PACE) times the clip's rate at the rate one lane measured, and
//! always one lane fewer than there are, so a block a reader waits for finds a free lane.

/// How an object is cut into blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cut {
    pub len: u64,
    pub block: u64,
}

impl Cut {
    pub fn new(len: u64, block: u64) -> Self {
        Self { len, block: block.max(1) }
    }

    /// How many blocks the object has.
    pub fn count(self) -> u64 {
        self.len.div_ceil(self.block)
    }

    /// The block that holds byte `offset`.
    pub fn index_of(self, offset: u64) -> u64 {
        offset / self.block
    }

    /// Where block `index` starts and how long it is; a block past the end is empty.
    pub fn range(self, index: u64) -> (u64, u64) {
        let start = index.saturating_mul(self.block).min(self.len);
        (start, (self.len - start).min(self.block))
    }

    /// The blocks that hold the `len` bytes from `offset`, the first and the last; a read of
    /// nothing names its offset's block.
    pub fn span_of(self, offset: u64, len: u64) -> Span {
        let last = offset.saturating_add(len.max(1) - 1).min(self.len.saturating_sub(1));
        let first = self.index_of(offset);
        (first, self.index_of(last).max(first))
    }
}

/// Blocks in a row: the first and the last.
pub(super) type Span = (u64, u64);

/// Why a block is fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// A reader waits for it: fetched at once, on any lane, at the line's speed.
    Waited,
    /// A read ahead asked for it, or it fills the window: nobody waits yet.
    Ahead,
}

/// The blocks one ranged request fetches: `count` in a row from `index`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Job {
    pub index: u64,
    pub count: u64,
    pub why: Why,
}

/// How long a run may be (module doc, Runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Runs {
    /// The block of the last read: a run is as long as its first block lies ahead of it.
    pub from: u64,
    /// The most blocks of one request.
    pub most: u64,
}

impl Runs {
    /// The most blocks of a run that starts at block `index`.
    fn most_at(self, index: u64) -> u64 {
        let most = self.most.max(1);
        index.checked_sub(self.from).map_or(most, |ahead| ahead.clamp(1, most))
    }
}

/// What the readers of a stream want now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Wish {
    /// The blocks a reader waits for.
    pub waited: Option<Span>,
    /// The blocks a read ahead waits for (`super::remote`, A read ahead).
    pub asked: Option<Span>,
    /// The window kept filled: from the block of the last read to the last block ahead.
    pub window: Span,
    /// What is fetched once the window is full: the blocks before the last read, when the
    /// whole clip is fetched (`super`, The whole clip).
    pub rest: Option<Span>,
}

/// What a lane fetches next (module doc). `present` has one entry per block, `flying` the
/// blocks other lanes fetch now; with `ahead` false only a block a reader waits for is chosen.
/// `runs` bounds the blocks of a request nobody waits for (module doc, Runs).
pub(super) fn next_job(
    present: &[bool],
    flying: &[u64],
    wish: &Wish,
    (ahead, runs): (bool, Runs),
) -> Option<Job> {
    let missing = |index: &u64| {
        let held = usize::try_from(*index).ok().and_then(|at| present.get(at));
        held.is_some_and(|held| !held) && !flying.contains(index)
    };
    let first_in = |span: Option<Span>| {
        let (first, last) = span?;
        (first..=last).find(missing).map(|index| (index, last))
    };
    if let Some((index, _)) = first_in(wish.waited) {
        return Some(Job { index, count: 1, why: Why::Waited });
    }
    if !ahead {
        return None;
    }
    let (index, last) = first_in(wish.asked)
        .or_else(|| first_in(Some(wish.window)))
        .or_else(|| first_in(wish.rest))?;
    let end = last.min(index.saturating_add(runs.most_at(index) - 1));
    let count = (index..=end).take_while(missing).count();
    Some(Job { index, count: u64::try_from(count).unwrap_or(1).max(1), why: Why::Ahead })
}

/// Whether block `index`, which is held, landed before a block handed out ahead of it (module
/// doc, In order): a block of `flying` lies at most `reach` blocks before it, with nothing but
/// held or flying blocks between the two.
pub(super) fn lands_early(index: u64, flying: &[u64], present: &[bool], reach: u64) -> bool {
    let held = |at: u64| usize::try_from(at).ok().and_then(|at| present.get(at)).copied();
    flying.iter().any(|&before| {
        before < index
            && index - before <= reach
            && (before + 1..index).all(|at| held(at) == Some(true) || flying.contains(&at))
    })
}

/// How many of `lanes` lanes may fetch ahead (module doc): `clip` and `lane` are bytes per
/// second, `lane` 0 before the first block was measured, `pace` the multiple of the clip's
/// rate the read-ahead aims at.
pub(super) fn ahead_lanes(clip: u64, lane: u64, lanes: usize, pace: u64) -> usize {
    let most = lanes.saturating_sub(1).max(1);
    if lane == 0 {
        return most;
    }
    let wanted = clip.saturating_mul(pace).div_ceil(lane).max(1);
    usize::try_from(wanted).unwrap_or(most).min(most)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block a request, as the first builds fetched.
    const SINGLE: Runs = Runs { from: 0, most: 1 };

    #[test]
    fn an_object_is_cut_into_whole_blocks_and_a_shorter_last_one() {
        let cut = Cut::new(10, 4);
        assert_eq!(cut.count(), 3);
        assert_eq!(
            (cut.index_of(0), cut.index_of(3), cut.index_of(4), cut.index_of(9)),
            (0, 0, 1, 2)
        );
        assert_eq!([cut.range(0), cut.range(1), cut.range(2)], [(0, 4), (4, 4), (8, 2)]);
        assert_eq!(cut.range(3), (10, 0), "past the end");
        assert_eq!(Cut::new(8, 4).count(), 2);
        assert_eq!(Cut::new(0, 4).count(), 0);
        assert_eq!(Cut::new(5, 0).count(), 5, "a block is never empty");
        // A read's bytes as blocks: within one, across three, to the end and no further.
        assert_eq!(
            [cut.span_of(1, 2), cut.span_of(3, 6), cut.span_of(8, 100)],
            [(0, 0), (0, 2), (2, 2)]
        );
        assert_eq!(cut.span_of(5, 0), (1, 1), "a read of nothing names its block");
    }

    #[test]
    fn a_waited_block_goes_first_then_an_asked_one_then_the_window_and_none_twice() {
        let present = [true, false, true, false, false, false];
        let job = |index, why| Some(Job { index, count: 1, why });
        let wish = Wish { waited: Some((3, 4)), asked: Some((1, 1)), window: (0, 2), rest: None };
        assert_eq!(
            next_job(&present, &[], &wish, (true, SINGLE)),
            job(3, Why::Waited),
            "a seek's block"
        );
        assert_eq!(
            next_job(&present, &[3], &wish, (true, SINGLE)),
            job(4, Why::Waited),
            "the next of its span on another lane"
        );
        assert_eq!(
            next_job(&present, &[3, 4], &wish, (true, SINGLE)),
            job(1, Why::Ahead),
            "then the asked"
        );
        assert_eq!(
            next_job(&present, &[3, 4], &wish, (false, SINGLE)),
            None,
            "a lane kept for the waited"
        );
        let rest = Wish { waited: None, asked: None, window: (2, 9), rest: None };
        assert_eq!(
            next_job(&present, &[], &rest, (true, SINGLE)),
            job(3, Why::Ahead),
            "from the position"
        );
        assert_eq!(
            next_job(&present, &[3, 4, 5], &rest, (true, SINGLE)),
            None,
            "it ends with the object"
        );
        let held = Wish { waited: Some((0, 0)), asked: Some((2, 2)), window: (0, 0), rest: None };
        assert_eq!(next_job(&present, &[], &held, (true, SINGLE)), None, "nothing is missing");
        let whole = Wish { waited: None, asked: None, window: (4, 5), rest: Some((0, 3)) };
        assert_eq!(
            next_job(&present, &[], &whole, (true, SINGLE)),
            job(4, Why::Ahead),
            "to the end first"
        );
        assert_eq!(
            next_job(&present, &[4, 5], &whole, (true, SINGLE)),
            job(1, Why::Ahead),
            "then before"
        );
        let past = Wish { waited: Some((9, 9)), asked: None, window: (9, 17), rest: None };
        assert_eq!(next_job(&present, &[], &past, (true, SINGLE)), None, "past the end");
    }

    /// Regression: the clip did not buffer in a line. Seven lanes fetch a
    /// clip of 40 blocks whole from block 10, each landing in an order of its own, with a seek
    /// to block 30 on the way: every block handed out is the first missing one after the read
    /// position (then the first of the clip), so no gap opens ahead of the position that no
    /// lane is fetching.
    #[test]
    fn the_lanes_take_the_next_missing_blocks_after_the_position_in_order_then_the_start() {
        const BLOCKS: u64 = 40;
        const LANES: usize = 7;
        let mut present = vec![false; 40];
        let mut flying: Vec<u64> = Vec::new();
        let mut position = 10_u64;
        let mut handed = Vec::new();
        let mut turn = 0_u64;
        loop {
            let wish = Wish {
                waited: None,
                asked: None,
                window: (position, BLOCKS - 1),
                rest: position.checked_sub(1).map(|before| (0, before)),
            };
            while flying.len() < LANES {
                let Some(job) = next_job(&present, &flying, &wish, (true, SINGLE)) else { break };
                let missing = |at: &u64| !present[usize::try_from(*at).unwrap()];
                let free = |at: &u64| missing(at) && !flying.contains(at);
                let next = (position..BLOCKS).find(free).or_else(|| (0..position).find(free));
                assert_eq!(Some(job.index), next, "the next missing block, held {present:?}");
                // No gap ahead of the position: what is missing before the block is flying.
                let ahead = if job.index >= position { position..job.index } else { 0..job.index };
                assert!(ahead.clone().all(|at| !missing(&at) || flying.contains(&at)), "{ahead:?}");
                flying.push(job.index);
                handed.push(job.index);
            }
            if flying.is_empty() {
                break;
            }
            // The lanes land in an order of their own: the newest, then the oldest, then one
            // of the middle.
            turn += 1;
            let at = match turn % 3 {
                0 => flying.len() - 1,
                1 => 0,
                _ => flying.len() / 2,
            };
            let landed = flying.remove(at);
            present[usize::try_from(landed).unwrap()] = true;
            if turn == 9 {
                position = 30;
            }
        }
        assert!(present.iter().all(|held| *held), "the whole clip");
        // Before the seek the blocks from 10 on, in order; after it the blocks from 30 to the
        // end, in order, then what was left, from the clip's start, in order.
        let seek = handed.iter().position(|at| *at == 30).expect("the seek's block");
        assert!(handed[..seek].windows(2).all(|pair| pair[1] == pair[0] + 1), "{handed:?}");
        assert_eq!(handed[0], 10);
        let after = &handed[seek..];
        let end = after.iter().position(|at| *at == BLOCKS - 1).expect("the clip's end");
        assert!(after[..=end].windows(2).all(|pair| pair[1] == pair[0] + 1), "{handed:?}");
        assert!(after[end + 1..].windows(2).all(|pair| pair[1] > pair[0]), "{handed:?}");
        assert_eq!(after[end + 1], 0, "then from the start");
    }

    /// Regression: a storage refused a clip after 443 requests for its 232 MB.
    /// That clip, opened at its start and fetched whole on seven lanes with runs of 16 blocks:
    /// the requests are counted, every block is fetched once, a block at the read position is
    /// a request of its own, and a seek costs a few small requests more.
    #[test]
    fn a_whole_clip_of_443_blocks_is_a_few_dozen_requests() {
        const BLOCKS: u64 = 443;
        let open = |seek_at: Option<usize>| {
            let mut present = vec![false; 443];
            let mut flying: Vec<Job> = Vec::new();
            let mut position = 0_u64;
            let mut jobs: Vec<Job> = Vec::new();
            loop {
                let wish = Wish {
                    waited: None,
                    asked: None,
                    window: (position, BLOCKS - 1),
                    rest: position.checked_sub(1).map(|before| (0, before)),
                };
                let runs = Runs { from: position, most: 16 };
                while flying.len() < 7 {
                    let blocks: Vec<u64> =
                        flying.iter().flat_map(|job| job.index..job.index + job.count).collect();
                    let Some(job) = next_job(&present, &blocks, &wish, (true, runs)) else { break };
                    flying.push(job);
                    jobs.push(job);
                }
                if flying.is_empty() {
                    break;
                }
                let landed = flying.remove(0);
                for at in landed.index..landed.index + landed.count {
                    let slot = &mut present[usize::try_from(at).unwrap()];
                    assert!(!std::mem::replace(slot, true), "block {at} was fetched twice");
                }
                if seek_at == Some(jobs.len()) {
                    position = 300;
                }
            }
            assert!(present.iter().all(|held| *held), "the whole clip");
            jobs
        };
        let jobs = open(None);
        let counts: Vec<u64> = jobs.iter().map(|job| job.count).collect();
        assert_eq!(counts[..6], [1, 1, 2, 4, 8, 16], "small at the position, then growing");
        assert!(counts.iter().all(|count| *count <= 16));
        assert_eq!(jobs.len(), 32, "443 requests before: {counts:?}");
        let sought = open(Some(10));
        assert!(sought.len() <= jobs.len() + 6, "a seek adds a few: {}", sought.len());
        let at = sought.iter().position(|job| job.index == 300).expect("the seek's block");
        assert_eq!(sought[at].count, 1, "a request of its own at the new position");
    }

    #[test]
    fn a_run_ends_at_a_held_or_flying_block_at_its_span_and_at_the_most() {
        let present = [false, false, false, true, false, false, false, false, false, false];
        let runs = Runs { from: 0, most: 4 };
        let job = |index, count| Some(Job { index, count, why: Why::Ahead });
        let whole = Wish { waited: None, asked: None, window: (0, 9), rest: None };
        assert_eq!(next_job(&present, &[0, 1], &whole, (true, runs)), job(2, 1), "a held block");
        assert_eq!(next_job(&present, &[0, 1, 2, 6], &whole, (true, runs)), job(4, 2), "a flying");
        assert_eq!(next_job(&present, &[0, 1, 2, 4], &whole, (true, runs)), job(5, 4), "the most");
        let window = Wish { window: (5, 6), ..whole };
        let far = Runs { from: 0, most: 16 };
        assert_eq!(next_job(&present, &[], &window, (true, far)), job(5, 2), "the span's end");
        // Before the read position nothing is near the playhead: full runs.
        let before = Wish { window: (9, 9), rest: Some((0, 8)), ..whole };
        let at_end = Runs { from: 9, most: 3 };
        assert_eq!(next_job(&present, &[9], &before, (true, at_end)), job(0, 3));
        // A block a reader waits for is one request, whatever lies beside it.
        let waited = Wish { waited: Some((4, 7)), ..whole };
        let alone = Some(Job { index: 4, count: 1, why: Why::Waited });
        assert_eq!(next_job(&present, &[], &waited, (true, far)), alone);
    }

    #[test]
    fn a_block_that_landed_before_one_handed_out_ahead_of_it_is_early() {
        let present = [true, false, true, true, false, true, true, true, true, true];
        // Block 1 flies: 2 and 3 landed before it.
        assert!(lands_early(2, &[1], &present, 7) && lands_early(3, &[1], &present, 7));
        assert!(!lands_early(0, &[1], &present, 7), "what lies before it did not");
        // Block 4 is missing and nobody fetches it: what lies behind it is an island of its
        // own, not a ragged front.
        assert!(!lands_early(5, &[1], &present, 7));
        assert!(lands_early(5, &[1, 4], &present, 7), "both fly: one front");
        assert!(lands_early(9, &[4], &present, 7) && !lands_early(9, &[4], &present, 4), "reach");
        assert!(!lands_early(2, &[], &present, 7), "nothing flies");
    }

    #[test]
    fn the_read_ahead_takes_the_lanes_that_bring_its_pace_and_leaves_one_free() {
        // A 100 Mbit/s clip on lanes of 140 Mbit/s, four times as fast: three lanes.
        assert_eq!(ahead_lanes(12_500_000, 17_500_000, 8, 4), 3);
        assert_eq!(ahead_lanes(2_500_000, 17_500_000, 8, 4), 1, "a small clip: one lane");
        assert_eq!(ahead_lanes(50_000_000, 17_500_000, 8, 4), 7, "never the last lane");
        assert_eq!(ahead_lanes(12_500_000, 0, 8, 4), 7, "not measured yet");
        assert_eq!(ahead_lanes(12_500_000, 17_500_000, 1, 4), 1, "one lane does both");
        assert_eq!(ahead_lanes(0, 17_500_000, 8, 4), 1);
    }
}
