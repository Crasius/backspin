//! The block arithmetic of a stream and the choice of the next block to fetch, pure.
//!
//! An object of `len` bytes is cut into blocks of `block` bytes, the last one shorter, and into
//! stretches of `stretch` bytes, whole blocks, which each lie in a file of their own (`super::cache`).
//! A fetch lane asks [`next_job`] what to fetch: a block a reader waits for, the newest wait before
//! the others, else the first missing block of the window ahead of the reader, else the first missing
//! block of the rest of the clip, else nothing. What another lane fetches is not chosen again, but
//! for a block a reader waits for that lies far back in a run: it is asked for on its own.
//!
//! # In order
//! So the lanes of a stream that fetches the whole clip hold the next missing blocks after the
//! read position, one run each, in order: the held part grows from the position to the clip's end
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
//! reader waits for is still a request of its own, so a seek's blocks come side by side. What nobody
//! waits for is taken as the missing blocks in a row from the chosen one, as many as the block lies
//! ahead of the read position and at most [`Runs::most`]: one block right at the position, then two,
//! four, eight and so on, so the blocks the playhead reaches next come on several lanes and the rest
//! of the clip in a few long requests. A run ends at a block that is held or that another lane
//! fetches.
//!
//! # Lanes for the read-ahead
//! [`ahead_lanes`] is how many lanes may fetch what nobody waits for: enough to bring
//! [`AHEAD_PACE`](super::AHEAD_PACE) times the clip's rate at the rate one lane measured, and always
//! a quarter fewer than there are ([`spared`]), so the blocks a reader waits for find free lanes.

/// Blocks of a run that come before a request of their own would bring them (our own).
const SOON: u64 = 2;

/// How an object is cut into blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Cut {
    pub len: u64,
    pub block: u64,
    pub stretch: u64,
}

impl Cut {
    /// `stretch` is brought to whole blocks.
    pub fn new(len: u64, block: u64, stretch: u64) -> Self {
        let block = block.max(1);
        Self { len, block, stretch: stretch.max(1).next_multiple_of(block) }
    }

    /// How many stretches the object has.
    pub fn stretches(self) -> u64 {
        self.len.div_ceil(self.stretch)
    }

    /// The stretch block `index` lies in.
    pub fn stretch_of(self, index: u64) -> u64 {
        index / (self.stretch / self.block)
    }

    /// The blocks of stretch `stretch`.
    pub fn blocks_of(self, stretch: u64) -> std::ops::Range<u64> {
        let each = self.stretch / self.block;
        stretch * each..((stretch + 1) * each).min(self.count())
    }

    /// The bytes of stretch `stretch`.
    pub fn stretch_len(self, stretch: u64) -> u64 {
        self.len.saturating_sub(stretch.saturating_mul(self.stretch)).min(self.stretch)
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
    /// It fills the window or the rest of the clip: nobody waits yet.
    Ahead,
}

/// The blocks one ranged request fetches: `count` in a row from `index`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Job {
    pub index: u64,
    pub count: u64,
    pub why: Why,
}

/// A ranged request in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Flight {
    /// The lane it is on.
    pub lane: usize,
    /// The block its next bytes are of, and the one behind its last.
    pub next: u64,
    pub end: u64,
    pub why: Why,
}

impl Flight {
    /// Whether it still brings block `index`.
    pub fn brings(&self, index: u64) -> bool {
        (self.next..self.end).contains(&index)
    }

    /// Whether it brings block `index` as soon as a request of its own would.
    fn brings_soon(&self, index: u64) -> bool {
        self.brings(index) && index < self.next + SOON
    }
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
pub(super) struct Wish<'a> {
    /// The blocks the readers wait for, the newest wait last.
    pub waited: &'a [Span],
    /// The window kept filled: from the block of the last read to the last block ahead.
    pub window: Span,
    /// What is fetched once the window is full: the blocks before the last read, when the
    /// whole clip is fetched (`super`, The whole clip).
    pub rest: Option<Span>,
}

/// What a lane fetches next (module doc). `present` has one entry per block, `flying` is what other
/// lanes fetch now; with `ahead` false only a block a reader waits for is chosen. `runs` bounds the
/// blocks of a request nobody waits for (module doc, Runs).
pub(super) fn next_job(
    present: &[bool],
    flying: &[Flight],
    wish: &Wish<'_>,
    (ahead, runs): (bool, Runs),
) -> Option<Job> {
    let lacks = |index: u64| {
        let held = usize::try_from(index).ok().and_then(|at| present.get(at));
        held.is_some_and(|held| !held)
    };
    let end = u64::try_from(present.len()).unwrap_or(u64::MAX);
    let late = |index: &u64| lacks(*index) && !flying.iter().any(|run| run.brings_soon(*index));
    let mut waited = wish.waited.iter().rev().map(|(first, last)| *first..=*last.min(&end));
    if let Some(index) = waited.find_map(|mut span| span.find(late)) {
        return Some(Job { index, count: 1, why: Why::Waited });
    }
    if !ahead {
        return None;
    }
    let missing = |index: &u64| lacks(*index) && !flying.iter().any(|run| run.brings(*index));
    let first_in = |(first, last): Span| {
        let last = last.min(end);
        (first..=last).find(missing).map(|index| (index, last))
    };
    let (index, last) = first_in(wish.window).or_else(|| first_in(wish.rest?))?;
    let end = last.min(index.saturating_add(runs.most_at(index) - 1));
    let count = (index..=end).take_while(missing).count();
    Some(Job { index, count: u64::try_from(count).unwrap_or(1).max(1), why: Why::Ahead })
}

/// Whether block `index`, which is held, landed before a block handed out ahead of it (module
/// doc, In order): a block of `flying` lies at most `reach` blocks before it, with nothing but
/// held or flying blocks between the two.
pub(super) fn lands_early(index: u64, flying: &[Flight], present: &[bool], reach: u64) -> bool {
    let held = |at: u64| usize::try_from(at).ok().and_then(|at| present.get(at)).copied();
    let is_flying = |at: u64| flying.iter().any(|flight| flight.brings(at));
    // The nearest one before it: what lies between that and a further one is held or flies too.
    let before = flying.iter().filter(|flight| flight.end <= index).map(|flight| flight.end - 1);
    before.max().is_some_and(|before| {
        index - before <= reach
            && (before + 1..index).all(|at| held(at) == Some(true) || is_flying(at))
    })
}

/// How many of `lanes` lanes are kept for the blocks a reader waits for (module doc): a quarter, one
/// at least; none of a single lane.
fn spared(lanes: usize) -> usize {
    (lanes / 4).max(1).min(lanes.saturating_sub(1))
}

/// The most of `lanes` lanes that fetch what nobody waits for.
pub(super) fn most_ahead(lanes: usize) -> usize {
    lanes.saturating_sub(spared(lanes)).max(1)
}

/// How many of `lanes` lanes may fetch ahead (module doc): `clip` and `lane` are bytes per
/// second, `lane` 0 before the first block was measured, `pace` the multiple of the clip's
/// rate the read-ahead aims at.
pub(super) fn ahead_lanes(clip: u64, lane: u64, lanes: usize, pace: u64) -> usize {
    let most = most_ahead(lanes);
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

    /// Runs in flight, each from its next block up to the one behind its last.
    fn flying(runs: &[(u64, u64)]) -> Vec<Flight> {
        let runs = runs.iter().enumerate();
        runs.map(|(lane, &(next, end))| Flight { lane, next, end, why: Why::Ahead }).collect()
    }

    /// Every one of `blocks` in flight on its own.
    fn singles(blocks: &[u64]) -> Vec<Flight> {
        flying(&blocks.iter().map(|block| (*block, block + 1)).collect::<Vec<_>>())
    }

    #[test]
    fn an_object_is_cut_into_whole_blocks_and_stretches_and_a_shorter_last_one() {
        let cut = Cut::new(10, 4, 4);
        assert_eq!((cut.count(), cut.stretches()), (3, 3));
        assert_eq!(
            (cut.index_of(0), cut.index_of(3), cut.index_of(4), cut.index_of(9)),
            (0, 0, 1, 2)
        );
        assert_eq!([cut.range(0), cut.range(1), cut.range(2)], [(0, 4), (4, 4), (8, 2)]);
        assert_eq!(cut.range(3), (10, 0), "past the end");
        assert_eq!(Cut::new(8, 4, 8).count(), 2);
        assert_eq!(Cut::new(0, 4, 8).count(), 0);
        assert_eq!(Cut::new(5, 0, 0).count(), 5, "a block is never empty");
        // A read's bytes as blocks: within one, across three, to the end and no further.
        assert_eq!(
            [cut.span_of(1, 2), cut.span_of(3, 6), cut.span_of(8, 100)],
            [(0, 0), (0, 2), (2, 2)]
        );
        assert_eq!(cut.span_of(5, 0), (1, 1), "a read of nothing names its block");
        // Five blocks, three to a stretch.
        let cut = Cut::new(18, 4, 9);
        assert_eq!((cut.stretch, cut.stretches()), (12, 2), "whole blocks");
        assert_eq!([0, 2, 3, 4].map(|block| cut.stretch_of(block)), [0, 0, 1, 1]);
        assert_eq!([cut.blocks_of(0), cut.blocks_of(1)], [0..3, 3..5]);
        assert_eq!([cut.stretch_len(0), cut.stretch_len(1), cut.stretch_len(2)], [12, 6, 0]);
    }

    #[test]
    fn a_waited_block_goes_first_then_the_window_and_none_twice() {
        let present = [true, false, true, false, false, false];
        let job = |index, why| Some(Job { index, count: 1, why });
        let next = |blocks: &[u64], wish: &Wish<'_>, ahead| {
            next_job(&present, &singles(blocks), wish, (ahead, SINGLE))
        };
        let wish = Wish { waited: &[(3, 4)], window: (0, 2), rest: None };
        assert_eq!(next(&[], &wish, true), job(3, Why::Waited), "a seek's block");
        assert_eq!(next(&[3], &wish, true), job(4, Why::Waited), "its next on another lane");
        assert_eq!(next(&[3, 4], &wish, true), job(1, Why::Ahead), "then the window");
        assert_eq!(next(&[3, 4], &wish, false), None, "a lane kept for the waited");
        let two = Wish { waited: &[(3, 3), (5, 5)], ..wish };
        assert_eq!(next(&[], &two, false), job(5, Why::Waited), "the newest wait first");
        assert_eq!(next(&[5], &two, false), job(3, Why::Waited), "then the one before");
        let rest = Wish { waited: &[], window: (2, 9), rest: None };
        assert_eq!(next(&[], &rest, true), job(3, Why::Ahead), "from the position");
        assert_eq!(next(&[3, 4, 5], &rest, true), None, "it ends with the object");
        let held = Wish { waited: &[(0, 0)], window: (0, 0), rest: None };
        assert_eq!(next(&[], &held, true), None, "nothing is missing");
        let whole = Wish { waited: &[], window: (4, 5), rest: Some((0, 3)) };
        assert_eq!(next(&[], &whole, true), job(4, Why::Ahead), "to the end first");
        assert_eq!(next(&[4, 5], &whole, true), job(1, Why::Ahead), "then before");
        let past = Wish { waited: &[(9, 9)], window: (9, 17), rest: None };
        assert_eq!(next(&[], &past, true), None, "past the end");
        // A run brings blocks 1 to 5: a reader does not wait for its end.
        let run = flying(&[(1, 6)]);
        let far =
            |span| next_job(&present, &run, &Wish { waited: &[span], ..wish }, (true, SINGLE));
        assert_eq!(far((4, 5)), job(4, Why::Waited), "far back in the run");
        assert_eq!(far((1, 1)), None, "its next block comes anyway");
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
            let mut flying: Vec<Flight> = Vec::new();
            let mut position = 0_u64;
            let mut jobs: Vec<Job> = Vec::new();
            loop {
                let rest = position.checked_sub(1).map(|before| (0, before));
                let wish = Wish { waited: &[], window: (position, BLOCKS - 1), rest };
                let runs = Runs { from: position, most: 16 };
                while flying.len() < 7 {
                    let Some(job) = next_job(&present, &flying, &wish, (true, runs)) else { break };
                    let end = job.index + job.count;
                    flying.push(Flight { lane: 0, next: job.index, end, why: job.why });
                    jobs.push(job);
                }
                if flying.is_empty() {
                    break;
                }
                let landed = flying.remove(0);
                for at in landed.next..landed.end {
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
        let next = |blocks: &[u64], wish: &Wish<'_>, runs| {
            next_job(&present, &singles(blocks), wish, (true, runs))
        };
        let whole = Wish { waited: &[], window: (0, 9), rest: None };
        assert_eq!(next(&[0, 1], &whole, runs), job(2, 1), "a held block");
        assert_eq!(next(&[0, 1, 2, 6], &whole, runs), job(4, 2), "a flying");
        assert_eq!(next(&[0, 1, 2, 4], &whole, runs), job(5, 4), "the most");
        let window = Wish { window: (5, 6), ..whole };
        let far = Runs { from: 0, most: 16 };
        assert_eq!(next(&[], &window, far), job(5, 2), "the span's end");
        // Before the read position nothing is near the playhead: full runs.
        let before = Wish { window: (9, 9), rest: Some((0, 8)), ..whole };
        assert_eq!(next(&[9], &before, Runs { from: 9, most: 3 }), job(0, 3));
        // A block a reader waits for is one request, whatever lies beside it.
        let waited = Wish { waited: &[(4, 7)], ..whole };
        let alone = Some(Job { index: 4, count: 1, why: Why::Waited });
        assert_eq!(next(&[], &waited, far), alone);
    }

    #[test]
    fn a_block_that_landed_before_one_handed_out_ahead_of_it_is_early() {
        let present = [true, false, true, true, false, true, true, true, true, true];
        let early =
            |index, blocks: &[u64], reach| lands_early(index, &singles(blocks), &present, reach);
        // Block 1 flies: 2 and 3 landed before it.
        assert!(early(2, &[1], 7) && early(3, &[1], 7));
        assert!(!early(0, &[1], 7), "what lies before it did not");
        // Block 4 is missing and nobody fetches it: what lies behind it is an island of its
        // own, not a ragged front.
        assert!(!early(5, &[1], 7));
        assert!(early(5, &[1, 4], 7), "both fly: one front");
        assert!(early(9, &[4], 7) && !early(9, &[4], 4), "reach");
        assert!(!early(2, &[], 7), "nothing flies");
    }

    #[test]
    fn the_read_ahead_takes_the_lanes_that_bring_its_pace_and_leaves_a_quarter_free() {
        // A 100 Mbit/s clip on lanes of 140 Mbit/s, four times as fast: three lanes.
        assert_eq!(ahead_lanes(12_500_000, 17_500_000, 8, 4), 3);
        assert_eq!(ahead_lanes(2_500_000, 17_500_000, 8, 4), 1, "a small clip: one lane");
        assert_eq!(ahead_lanes(50_000_000, 17_500_000, 8, 4), 6, "never the last two of eight");
        assert_eq!(ahead_lanes(12_500_000, 0, 16, 4), 12, "not measured yet");
        assert_eq!([1, 2, 3].map(most_ahead), [1, 1, 2], "one lane does both");
        assert_eq!(ahead_lanes(0, 17_500_000, 8, 4), 1);
    }
}
