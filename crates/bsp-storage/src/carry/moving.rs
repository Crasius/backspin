//! A move and how its clips went ([`Moving`]): which are under way, which wait, and what follows when one
//! of them ended.
//!
//! # What fails
//! - **A clip alone** (`Unable::Clip`) is told with its reason, and the others go on. [`IN_A_ROW`] of them
//!   without one that went between them are no accident: the move waits for the user.
//! - **A clip that stays** (`Unable::Stays`), because only the user can say which of two versions is
//!   wanted, is told the same way, and any number of them stops nothing: nothing failed.
//! - **A clip that may go another time** (`Unable::Again`) is tried [`TRIES`] times.
//! - **What passes by itself** (`Unable::Later`), a place that is busy or a clip that somebody watches, is no
//!   clip's fault and counts for none.
//! - **A place that is not reached** (`Unable::Away`) is the same.
//!
//! Clips of the last three kinds wait behind the others. When only such clips are left, or [`IN_A_ROW`]
//! of them came without one that went between them, the move rests, from [`REST`] up to
//! [`LONGEST_REST`], and tries them first after that. After [`RESTS`] rests that brought no clip further it
//! is no use to try again by itself: the move holds and says why. Only while a place is not reached it goes on
//! trying, so a night without a line ends no move.
//! - **What only the user can end** (`Unable::Move`): everything under way stops and the move holds. A
//!   storage that is not there or not ready is waited for instead (`super::Board`): its own page says
//!   what the user can do, and the move goes on by itself once that is done.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use bsp_i18n::{Kept, kept};
use bsp_model::addon::AddonId;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::clip_move::order::{Book, Goes, Line, Order, Pins, Stand};

use super::count::Count;
use super::tally::Tally;
use super::way::{Arrived, Seat, Unable};
use super::{Shown, UnderWay};

/// Failed clips in a row that stop a move (our own).
const IN_A_ROW: u32 = 3;
/// How often a clip is tried whose failure may pass (our own).
const TRIES: u32 = 3;
/// The first rest after a round in which no clip went, and the longest (our own).
const REST: TimeSpan = TimeSpan::from_secs(30);
const LONGEST_REST: TimeSpan = TimeSpan::from_secs(5 * 60);
/// Rests in a row that bring nothing before the move holds.
const RESTS: u32 = 3;

/// What the user or the host wants of the move that is under way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Wish {
    #[default]
    Goes,
    Stop,
    /// It cannot go on, for this reason.
    Hold(Kept),
    /// The host ends; the move goes on with the next one.
    Leave,
}

/// How a clip's way ended.
pub(super) type Went = Result<Arrived, Unable>;

/// What a move is about, without its clips.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Between {
    pub(super) id: String,
    pub(super) from: AddonId,
    pub(super) to: Goes,
    pub(super) delete: bool,
    /// The very places, once they are known.
    pub(super) pins: Option<Pins>,
}

/// A move, its clips and how they went (module doc).
pub(super) struct Moving {
    pub(super) order: Order,
    bytes: u64,
    pub(super) book: Book,
    /// Places in the order's list.
    pub(super) waiting: VecDeque<usize>,
    pub(super) open: BTreeMap<usize, Arc<Seat>>,
    /// What the leader has not looked at yet.
    pub(super) ended: Vec<(usize, Went)>,
    tries: HashMap<usize, u32>,
    /// Shared with everybody who is told, so a word of the move copies none of it.
    failed: Arc<Vec<(ClipId, Kept)>>,
    /// Clips that arrived and of which something is still at X.
    left: Arc<Vec<(ClipId, Kept)>>,
    /// Clips that arrived where an older copy of them stays.
    twice: Arc<Vec<ClipId>>,
    pub(super) done: u64,
    pub(super) done_bytes: u64,
    /// The bytes of the clips that wait, those that wait for a rest among them.
    waiting_bytes: u64,
    /// Clips that wait for the end of the next rest.
    pub(super) later: Vec<usize>,
    /// Failures without a clip that went between them: of a clip alone, and those that may pass.
    in_a_row: u32,
    passing: u32,
    /// Rests without one: all, and those since a place was not reached.
    rests: u32,
    idle: u32,
    pub(super) wish: Wish,
    pub(super) waits: Option<Kept>,
    pub(super) tally: Tally,
    /// What went for the clips that are not open any more, also twice.
    pub(super) sent: u64,
    pub(super) count: Count,
}

impl Moving {
    pub(super) fn new(order: Order, book: Book) -> Self {
        let said = book.read();
        let mut own = Self {
            bytes: order.list.iter().map(|(_, bytes)| bytes).sum(),
            order,
            book,
            waiting: VecDeque::new(),
            open: BTreeMap::new(),
            ended: Vec::new(),
            tries: HashMap::new(),
            failed: Arc::default(),
            left: Arc::default(),
            twice: Arc::default(),
            done: 0,
            done_bytes: 0,
            waiting_bytes: 0,
            later: Vec::new(),
            in_a_row: 0,
            passing: 0,
            rests: 0,
            idle: 0,
            wish: Wish::Goes,
            waits: None,
            tally: Tally::default(),
            sent: 0,
            count: Count::default(),
        };
        let (mut failed, mut left, mut twice) = (Vec::new(), Vec::new(), Vec::new());
        for (at, (clip, bytes)) in own.order.list.iter().enumerate() {
            match said.get(clip) {
                Some(line @ (Line::Done(_) | Line::Left(..) | Line::Twice(_))) => {
                    own.done += 1;
                    own.done_bytes += bytes;
                    match line {
                        Line::Left(_, why) => left.push((*clip, why.clone())),
                        Line::Twice(_) => twice.push(*clip),
                        _ => {}
                    }
                }
                Some(Line::Failed(why)) => failed.push((*clip, why.clone())),
                Some(Line::Again) | None => {
                    own.waiting.push_back(at);
                    own.waiting_bytes += bytes;
                }
            }
        }
        (own.failed, own.left, own.twice) = (Arc::new(failed), Arc::new(left), Arc::new(twice));
        own
    }

    pub(super) fn between(&self) -> Between {
        let own = &self.order;
        let (from, to) = (own.from.clone(), own.to.clone());
        Between { id: own.id.clone(), from, to, delete: own.delete, pins: own.pins.clone() }
    }

    /// The next clip that is to go, on its `seat`.
    pub(super) fn opens(&mut self, seat: impl FnOnce() -> Arc<Seat>) -> Option<(usize, Arc<Seat>)> {
        let at = self.waiting.pop_front()?;
        self.waiting_bytes -= self.bytes_of(at);
        let seat = seat();
        self.open.insert(at, Arc::clone(&seat));
        Some((at, seat))
    }

    fn bytes_of(&self, at: usize) -> u64 {
        self.order.list.get(at).map_or(0, |(_, bytes)| *bytes)
    }

    /// The clip at `at` of the list waits for its turn once more, before the others.
    fn waits_again(&mut self, at: usize) {
        self.waiting.push_front(at);
        self.waiting_bytes += self.bytes_of(at);
    }

    pub(super) fn write(&mut self, clip: Option<ClipId>, line: &Line) {
        if let Err(error) = self.book.write(clip, line) {
            // It costs one more look at the clip after a restart.
            tracing::warn!("The book of the move was not written: {error}");
        }
    }

    /// The clip at `at` of the list ended.
    pub(super) fn settle(&mut self, at: usize, went: Went) {
        let Some(&(clip, bytes)) = self.order.list.get(at) else { return };
        self.sent += self.open.remove(&at).map_or(0, |seat| seat.progress.sent());
        match went {
            // A clip that is not in the library any more is nobody's to move.
            Ok(arrived) => {
                self.done += 1;
                self.done_bytes += bytes;
                (self.in_a_row, self.passing, self.rests, self.idle) = (0, 0, 0, 0);
                self.waits = None;
                let size = arrived.bytes.unwrap_or(bytes);
                let line = match arrived.left {
                    Some(why) => {
                        Arc::make_mut(&mut self.left).push((clip, why.clone()));
                        Line::Left(size, why)
                    }
                    None if arrived.is_twice => {
                        Arc::make_mut(&mut self.twice).push(clip);
                        Line::Twice(size)
                    }
                    None => Line::Done(size),
                };
                self.write(Some(clip), &line);
            }
            Err(Unable::Stays(why)) => self.fails(clip, why),
            Err(Unable::Stopped) => self.waits_again(at),
            Err(Unable::Move(why)) => {
                self.waits_again(at);
                if self.wish == Wish::Goes {
                    self.wish = Wish::Hold(why);
                }
            }
            Err(Unable::Later(why)) => self.puts_off(at, why),
            Err(Unable::Away(why)) => {
                self.idle = 0;
                self.puts_off(at, why);
            }
            Err(Unable::Again(why)) => {
                let tries = self.tries.entry(at).or_default();
                *tries += 1;
                if *tries < TRIES { self.puts_off(at, why) } else { self.fails(clip, why) }
            }
            Err(Unable::Clip(why)) => {
                self.in_a_row += 1;
                self.fails(clip, why.clone());
                if self.in_a_row >= IN_A_ROW && self.wish == Wish::Goes {
                    self.wish = Wish::Hold(kept!("carry.in_a_row", why));
                }
            }
        }
    }

    /// The clip at `at` of the list waits for the end of the next rest.
    fn puts_off(&mut self, at: usize, why: Kept) {
        self.later.push(at);
        self.waiting_bytes += self.bytes_of(at);
        self.passing += 1;
        self.waits = Some(why);
    }

    /// Whether no further clip starts before a rest (module doc, What fails).
    pub(super) const fn is_tired(&self) -> bool {
        self.passing >= IN_A_ROW
    }

    /// How long the move rests now; what waited for that goes first after it. `None` once that is no use any
    /// more: the move holds.
    pub(super) fn rests_for(&mut self) -> Option<TimeSpan> {
        if self.idle >= RESTS
            && let Some(why) = self.waits.take()
        {
            self.wish = Wish::Hold(kept!("carry.no_use", why));
            return None;
        }
        self.idle += 1;
        let pause = REST.mul(1_i64 << self.rests.min(8)).min(LONGEST_REST);
        self.rests += 1;
        self.passing = 0;
        for at in self.later.drain(..).rev() {
            self.waiting.push_front(at);
        }
        Some(pause)
    }

    fn fails(&mut self, clip: ClipId, why: Kept) {
        tracing::warn!("Clip {clip} is not moved: {}", why.source());
        self.write(Some(clip), &Line::Failed(why.clone()));
        Arc::make_mut(&mut self.failed).push((clip, why));
    }

    /// The bytes of the clips under way that are there, and what is left of them.
    pub(super) fn under_way(&self) -> (u64, u64) {
        let each = self.open.iter().filter_map(|(at, seat)| {
            let bytes = self.order.list.get(*at)?.1;
            let done = seat.progress.bytes().0.min(bytes);
            Some((done, bytes - done))
        });
        each.fold((0, 0), |sum, own| (sum.0 + own.0, sum.1 + own.1))
    }

    /// The mean of the parts of the clips under way, which are cut into ones of `size`.
    pub(super) fn part(&self, size: u64) -> u64 {
        let each = self.open.keys().filter_map(|at| self.order.list.get(*at));
        let sum = |sum: (u64, u64), own: &(ClipId, u64)| {
            (sum.0 + own.1, sum.1 + own.1.div_ceil(size.max(1)))
        };
        let (bytes, parts) = each.fold((0, 0), sum);
        bytes.checked_div(parts).unwrap_or(size)
    }

    pub(super) fn shown(&self) -> Shown {
        let (there, _) = self.under_way();
        let (bytes, clips) = (self.done_bytes + there, u64::try_from(self.order.list.len()));
        let clips = clips.unwrap_or(u64::MAX);
        let waits = self.waiting.len() + self.later.len() + self.open.len();
        let left = self.waiting_bytes + self.under_way().1;
        let left = (left, u64::try_from(waits).unwrap_or(u64::MAX));
        let is_moving = !self.open.is_empty();
        let under_way = self.open.iter().filter_map(|(at, seat)| {
            let (clip, bytes) = *self.order.list.get(*at)?;
            Some(UnderWay { clip, bytes, done: seat.progress.bytes().0.min(bytes) })
        });
        // One part that is sent again beside others that go is nothing the move waits for.
        let mut problems = self.open.values().map(|seat| seat.progress.problem());
        let problem = problems.next().flatten().filter(|_| problems.all(|own| own.is_some()));
        Shown {
            from: self.order.from.clone(),
            to: self.order.to.clone(),
            delete: self.order.delete,
            clips,
            bytes: self.bytes,
            done: self.done,
            done_bytes: bytes,
            rate: if is_moving { self.tally.rate() } else { 0 },
            left: self.tally.left(left).filter(|_| is_moving),
            took: self.tally.took().filter(|_| self.order.stand == Stand::Ended),
            under_way: under_way.collect(),
            failed: Arc::clone(&self.failed),
            left_there: Arc::clone(&self.left),
            twice: Arc::clone(&self.twice),
            stand: self.order.stand.clone(),
            waits: if is_moving { problem } else { self.waits.clone() },
            is_stopping: !matches!(self.wish, Wish::Goes),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bsp_cloud::pace::Progress;

    use super::*;

    /// A move of two clips. It writes to a folder that is not there.
    fn moving() -> Moving {
        let list = (0..2).map(|at| (ClipId::from_u128(at), 1)).collect();
        let order = Order::new(AddonId::new("x").unwrap(), Goes::THIS_PC, true, list);
        Moving::new(order, Book::beside(Path::new("no such folder/clip-move")))
    }

    /// Every clip has its turn and waits for the next rest for `why`; that rest.
    fn turn(own: &mut Moving, why: fn(Kept) -> Unable) -> Option<TimeSpan> {
        while let Some((at, _)) = own.opens(|| Arc::new(Seat { progress: Progress::new() })) {
            own.settle(at, Err(why("busy".into())));
        }
        own.rests_for()
    }

    /// Regression: a move whose last clips could never go rested and tried again for ever.
    #[test]
    fn a_move_that_rests_for_nothing_holds_and_says_why() {
        let mut own = moving();
        for rest in 0..RESTS {
            assert!(turn(&mut own, Unable::Later).is_some(), "{rest}");
        }
        assert_eq!(own.wish, Wish::Goes);
        assert_eq!(turn(&mut own, Unable::Later), None);
        assert_eq!(own.wish, Wish::Hold(kept!("carry.no_use", why = Kept::from("busy"))));
        assert_eq!(own.failed.len(), 0, "no clip is to blame");
    }

    /// A clip that went says that it is of use, and a night without a line ends no move.
    #[test]
    fn a_move_goes_on_resting_while_it_gets_further_or_a_place_is_away() {
        let mut own = moving();
        for _ in 0..4 * RESTS {
            assert!(turn(&mut own, Unable::Away).is_some());
        }
        // The last of these rests is the first one that is of no use.
        for _ in 1..RESTS {
            assert!(turn(&mut own, Unable::Later).is_some());
        }
        let (at, _) = own.opens(|| Arc::new(Seat { progress: Progress::new() })).unwrap();
        own.settle(at, Ok(Arrived { bytes: None, left: None, is_twice: false }));
        for _ in 0..RESTS {
            assert!(turn(&mut own, Unable::Later).is_some());
        }
        assert_eq!(turn(&mut own, Unable::Later), None);
    }
}
