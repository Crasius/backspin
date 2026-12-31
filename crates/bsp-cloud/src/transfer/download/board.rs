//! What the threads of one download share ([`Board`]): the runs of pieces nobody fetches yet, who fetches
//! which, how much came, and the first failure. Which pieces are there is the file's own to know
//! (`super::partial`).

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_i18n::text;
use bsp_model::time::{Clock, Timestamp};

use super::partial::Partial;
use super::share::{Left, Pace, Run, Speed};
use crate::pace::Progress;
use crate::pages::Pages;
use crate::target::{ByteRange, Cut};
use crate::transfer::file::Source;
use crate::transfer::{PartPlan, TransferError};

/// Bytes after which the caller hears how far it is, besides every piece that is done (our own).
const TOLD: u64 = 4 << 20;

/// The board of a download (module doc).
pub(super) struct Board<'p> {
    partial: &'p Partial,
    progress: &'p Progress,
    clock: &'p dyn Clock,
    state: Mutex<State>,
    /// Notified when a piece is done, when a thread that fetches ends, and by the first failure.
    done: Condvar,
    /// The same, and when more came.
    moved: Condvar,
}

struct State {
    missing: VecDeque<Run>,
    /// A thread waits for a lane to take the next of them.
    is_awaited: bool,
    /// What each thread fetches, by its number.
    works: Vec<Work>,
    /// What came so far, the pieces of an earlier try with it.
    came: u64,
    /// Threads that fetch or wait for a lane.
    working: usize,
    failure: Option<TransferError>,
}

/// What a thread fetches.
#[derive(Default)]
struct Work {
    run: Run,
    /// Bytes of its piece `run.next` that came.
    within: u64,
    /// When it asked for what comes now; none before it asked for anything.
    asked: Option<Timestamp>,
    /// When the first bytes of that came, and how many did.
    first: Option<Timestamp>,
    came: u64,
    /// Ends its call.
    cut: Arc<Cut>,
    /// Held while it writes ([`Worker::writes`]).
    writing: Arc<Mutex<()>>,
}

impl Work {
    fn of(run: Run) -> Self {
        Self { run, ..Self::default() }
    }

    /// What it did since it asked; none before.
    fn pace(&self, now: Timestamp) -> Option<Pace> {
        let asked = self.asked?;
        let waited = self.first.map(|first| first.since(asked));
        Some(Pace { span: now.since(asked), waited, came: self.came })
    }

    /// What is left of its run of the `pieces`; none when it is over.
    fn left(&self, pieces: PartPlan) -> Option<Left> {
        let piece = pieces.part(self.run.next).filter(|_| !self.run.is_over())?;
        let now = piece.len.saturating_sub(self.within);
        Some(Left { now, behind: self.run.end - self.run.next - 1 })
    }
}

impl<'p> Board<'p> {
    /// The board for what `partial` lacks, in runs that fill `lanes`: none longer than `most` bytes.
    pub(super) fn new(
        partial: &'p Partial,
        (progress, clock): (&'p Progress, &'p dyn Clock),
        (lanes, most): (usize, u64),
    ) -> Self {
        let missing = partial.missing();
        let most = most / partial.pieces().part_size().as_bytes();
        let most = u32::try_from(most).unwrap_or(u32::MAX).max(1);
        let each = u32::try_from(missing.len().div_ceil(lanes)).unwrap_or(u32::MAX);
        let missing: VecDeque<Run> = Run::cut(&missing, each.clamp(1, most)).into();
        let state = State {
            missing,
            is_awaited: false,
            works: Vec::new(),
            came: partial.bytes(),
            working: 0,
            failure: None,
        };
        let (done, moved) = (Condvar::new(), Condvar::new());
        Self { partial, progress, clock, state: Mutex::new(state), done, moved }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A thread that panicked ends the download with its panic; the counts it left are whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        self.done.notify_all();
        self.moved.notify_all();
    }

    /// One more thread that waits for a lane, for the next run nobody fetches; none when there is no such
    /// run, or one waits already.
    pub(super) fn joins(&self) -> Option<Worker<'_, 'p>> {
        let mut state = self.state();
        if state.failure.is_some() || state.missing.is_empty() || state.is_awaited {
            return None;
        }
        state.is_awaited = true;
        state.working += 1;
        state.works.push(Work::default());
        Some(Worker { board: self, number: state.works.len() - 1 })
    }

    /// The file, to read it again beside what is fetched.
    pub(super) fn source(&self) -> Result<Source, TransferError> {
        self.partial.source().map_err(TransferError::file(text!("file.read")))
    }

    /// Waits until everything before `end` is in the file; `false` when that will not be.
    pub(super) fn waits_for(&self, end: u64) -> bool {
        let is_awaited = |state: &mut State| {
            state.failure.is_none() && state.working > 0 && !self.partial.has_all_before(end)
        };
        let state = self.done.wait_while(self.state(), is_awaited);
        let state = state.unwrap_or_else(PoisonError::into_inner);
        state.failure.is_none() && self.partial.has_all_before(end)
    }

    /// Tells `told` what came, more each time, until every thread that fetches has ended.
    pub(super) fn watch(&self, told: &dyn Fn(u64)) {
        let mut most = 0;
        let mut state = self.state();
        while state.working > 0 {
            let came = state.came;
            drop(state);
            if came > most {
                most = came;
                told(came);
            }
            let is_same = |state: &mut State| state.working > 0 && state.came <= most;
            let woken = self.moved.wait_while(self.state(), is_same);
            state = woken.unwrap_or_else(PoisonError::into_inner);
        }
        let came = state.came;
        drop(state);
        told(came.max(most));
    }

    /// Notes why the download ends, and ends every call that is on its way; the first failure stays.
    pub(super) fn fail(&self, error: TransferError) {
        let mut state = self.state();
        state.failure.get_or_insert(error);
        let cuts: Vec<_> = state.works.iter().map(|own| Arc::clone(&own.cut)).collect();
        drop(state);
        self.tell();
        for own in cuts {
            own.end();
        }
    }

    pub(super) fn failed(&self) -> bool {
        self.state().failure.is_some()
    }

    /// The first failure, once every thread has ended.
    pub(super) fn ended(self) -> Result<(), TransferError> {
        let state = self.state.into_inner().unwrap_or_else(PoisonError::into_inner);
        state.failure.map_or(Ok(()), Err)
    }
}

/// A thread that fetches ([`Board::joins`]), until this is dropped.
pub(super) struct Worker<'a, 'p> {
    board: &'a Board<'p>,
    number: usize,
}

impl<'p> Worker<'_, 'p> {
    pub(super) const fn board(&self) -> &Board<'p> {
        self.board
    }

    /// Runs `with` on what this thread fetches.
    fn work<T>(&self, with: impl FnOnce(&mut Work) -> T) -> Option<T> {
        self.board.state().works.get_mut(self.number).map(with)
    }

    /// It has its lane and takes the run it waited for; `false` when the download ended.
    pub(super) fn takes_next(&self) -> bool {
        let mut state = self.board.state();
        if state.failure.is_some() {
            return false;
        }
        state.is_awaited = false;
        let run = state.missing.pop_front();
        let Some((run, own)) = run.zip(state.works.get_mut(self.number)) else { return false };
        *own = Work::of(run);
        true
    }

    /// Takes a part of the run that would be done last, once every run is taken (`super::share`); `false`
    /// when that does not help.
    pub(super) fn helps(&self) -> bool {
        let (now, pieces) = (self.board.clock.now(), self.board.partial.pieces());
        let mut state = self.board.state();
        if state.failure.is_some() || !state.missing.is_empty() {
            return false;
        }
        let own = state.works.get(self.number).and_then(|own| own.pace(now));
        let Some(speed) = own.and_then(|own| Speed::of(own, pieces.part_size().as_bytes())) else {
            return false;
        };
        let each = state.works.iter().enumerate().filter_map(|(number, other)| {
            let (alone, count) = speed.takes(other.pace(now)?, other.left(pieces)?)?;
            Some((alone, number, count))
        });
        let Some((_, slowest, count)) = each.max() else { return false };
        let Some(other) = state.works.get_mut(slowest) else { return false };
        let mut run = other.run;
        run.next = run.end.saturating_sub(count).max(run.next);
        other.run.end = run.next;
        // What came of the piece it is in the middle of does not count any more.
        let (lost, over) = if other.run.is_over() {
            let hold = (Arc::clone(&other.cut), Arc::clone(&other.writing));
            (std::mem::take(&mut other.within), Some(hold))
        } else {
            (0, None)
        };
        if let Some(own) = state.works.get_mut(self.number) {
            *own = Work::of(run);
        }
        state.came -= lost;
        drop(state);
        self.board.progress.take_back(lost);
        if let Some((cut, writing)) = over {
            cut.end();
            // What it writes at this moment is there before anything of this thread, and nothing of it after.
            drop(writing.lock().unwrap_or_else(PoisonError::into_inner));
        }
        tracing::debug!("{count} pieces of a download go over a faster connection.");
        true
    }

    /// The piece it fetches now; none when its run is over, or the download is.
    pub(super) fn piece(&self) -> Option<ByteRange> {
        self.goes_on().and_then(|(run, _)| self.board.partial.pieces().part(run.next))
    }

    /// What is left of its run; none when it is over, or the download is.
    pub(super) fn rest(&self) -> Option<ByteRange> {
        let (run, within) = self.goes_on()?;
        let pieces = self.board.partial.pieces();
        let (next, last) = (pieces.part(run.next)?, pieces.part(run.end - 1)?);
        let (start, end) = (next.start + within, last.start + last.len);
        Some(ByteRange { start, len: end - start })
    }

    /// Its run and the bytes of the piece in it that came.
    fn goes_on(&self) -> Option<(Run, u64)> {
        let state = self.board.state();
        let own = state.works.get(self.number).filter(|own| !own.run.is_over())?;
        state.failure.is_none().then_some((own.run, own.within))
    }

    /// It asks the target now, with what ends the call.
    pub(super) fn asks(&self) -> Arc<Cut> {
        let now = self.board.clock.now();
        let asks = |own: &mut Work| {
            (own.asked, own.first, own.came) = (Some(now), None, 0);
            Arc::clone(&own.cut)
        };
        self.work(asks).unwrap_or_default()
    }

    /// `bytes` more of its piece came, over the line unless they were `here`; `false` when the piece is not
    /// its any more.
    pub(super) fn came(&self, bytes: u64, here: bool) -> bool {
        if !here {
            self.board.progress.went(bytes);
        }
        let mut state = self.board.state();
        let is_over = state.failure.is_some();
        let own = state.works.get_mut(self.number).filter(|own| !is_over && !own.run.is_over());
        let Some(own) = own else { return false };
        if own.first.is_none() && own.asked.is_some() {
            own.first = Some(self.board.clock.now());
        }
        own.came += bytes;
        own.within += bytes;
        let before = state.came;
        state.came += bytes;
        if state.came / TOLD != before / TOLD {
            self.board.moved.notify_all();
        }
        drop(state);
        self.board.progress.came(bytes);
        true
    }

    /// The first `len` bytes of `pages`, of its piece, go to `at` of the file; `false` when the piece is not its
    /// any more, and then nothing is written. The other connection brings all of it, and the sums may have read
    /// that: what this one had would change the file behind them.
    pub(super) fn writes(&self, pages: &mut Pages, len: usize, at: u64) -> io::Result<bool> {
        let writing = self.work(|own| Arc::clone(&own.writing)).unwrap_or_default();
        let _held = writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.goes_on().is_none() {
            return Ok(false);
        }
        self.board.partial.write(pages, len, at).map(|()| true)
    }

    /// Its piece is in the file, with this checksum; the next one of its run.
    pub(super) fn records(&self, crc64nvme: u64) -> Option<ByteRange> {
        let lands = |own: &mut Work| {
            let number = own.run.next;
            let is_own = !own.run.is_over();
            if is_own {
                (own.run.next, own.within) = (number + 1, 0);
            }
            is_own.then_some(number)
        };
        // Another connection brings it for none.
        let number = self.work(lands).flatten()?;
        if let Err(error) = self.board.partial.record(number, crc64nvme) {
            self.board.fail(TransferError::file(text!("file.write_journal"))(error));
            return None;
        }
        // Under the lock, so nobody between its look and its sleep misses it.
        let state = self.board.state();
        self.board.tell();
        drop(state);
        self.piece()
    }
}

impl Drop for Worker<'_, '_> {
    fn drop(&mut self) {
        self.board.state().working -= 1;
        self.board.tell();
    }
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
