//! What the threads of one download share ([`Board`]): the ranges nobody fetches yet, how much came,
//! and the first failure. Which ranges are there is the file's own to know (`super::partial`).

use std::collections::VecDeque;
use std::io;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use bsp_i18n::text;

use super::partial::Partial;
use crate::pace::Progress;
use crate::pages::Pages;
use crate::target::ByteRange;
use crate::transfer::TransferError;
use crate::transfer::file::Source;

/// Bytes after which the caller hears how far it is, besides every range that is done (our own).
const TOLD: u64 = 4 << 20;

/// The board of a download (module doc).
pub(super) struct Board<'p> {
    partial: &'p Partial,
    progress: &'p Progress,
    state: Mutex<State>,
    /// Notified when a range is done, when a thread of the ranges ends, and by the first failure.
    done: Condvar,
    /// The same, and when more came.
    moved: Condvar,
}

struct State {
    missing: VecDeque<u32>,
    /// What came so far, the ranges of an earlier try with it.
    came: u64,
    /// Threads that fetch.
    working: usize,
    failure: Option<TransferError>,
}

impl<'p> Board<'p> {
    pub(super) fn new(partial: &'p Partial, progress: &'p Progress) -> Self {
        let missing = partial.missing().into();
        let state = State { missing, came: partial.bytes(), working: 0, failure: None };
        let (done, moved) = (Condvar::new(), Condvar::new());
        Self { partial, progress, state: Mutex::new(state), done, moved }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // A thread that panicked ends the download with its panic; the counts it left are whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        self.done.notify_all();
        self.moved.notify_all();
    }

    /// How many ranges nobody fetches yet.
    pub(super) fn missing(&self) -> usize {
        self.state().missing.len()
    }

    /// One more thread is about to fetch; it ends with what this gives.
    pub(super) fn works(&self) -> Works<'_, 'p> {
        self.state().working += 1;
        Works(self)
    }

    /// The next range to fetch; `None` when there is none or the download ended.
    pub(super) fn next(&self) -> Option<(u32, ByteRange)> {
        let mut state = self.state();
        if state.failure.is_some() {
            return None;
        }
        let number = state.missing.pop_front()?;
        self.partial.ranges().part(number).map(|range| (number, range))
    }

    /// `bytes` more came.
    pub(super) fn came(&self, bytes: u64) {
        self.progress.add(bytes);
        let mut state = self.state();
        let before = state.came;
        state.came += bytes;
        if state.came / TOLD != before / TOLD {
            self.moved.notify_all();
        }
    }

    /// `bytes` of a try that failed do not count.
    pub(super) fn took_back(&self, bytes: u64) {
        self.progress.take_back(bytes);
        self.state().came -= bytes;
    }

    /// The first `len` bytes of `pages` go to `at` of the file.
    pub(super) fn write(&self, pages: &mut Pages, len: usize, at: u64) -> io::Result<()> {
        self.partial.write(pages, len, at)
    }

    /// Range `number` is in the file, with this checksum.
    pub(super) fn record(&self, number: u32, crc64nvme: u64) {
        if let Err(error) = self.partial.record(number, crc64nvme) {
            return self.fail(TransferError::file(text!("file.write_journal"))(error));
        }
        // Under the lock, so nobody between its look and its sleep misses it.
        let _held = self.state();
        self.tell();
    }

    /// The file, to read it again beside the ranges.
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

    /// Notes why the download ends; the first failure stays.
    pub(super) fn fail(&self, error: TransferError) {
        self.state().failure.get_or_insert(error);
        self.tell();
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

/// A thread that fetches ([`Board::works`]).
pub(super) struct Works<'a, 'p>(&'a Board<'p>);

impl Drop for Works<'_, '_> {
    fn drop(&mut self) {
        self.0.state().working -= 1;
        self.0.tell();
    }
}
