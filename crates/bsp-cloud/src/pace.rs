//! What a transfer waits with ([`Pace`]) and how far it is ([`Progress`]).
//!
//! The user's limits on the line are not here: every byte pays for itself at the socket
//! (`crate::limit`).
//!
//! # The reader
//! [`Watched`] counts what it passed on into the transfer's [`Progress`] and fails with
//! [`stopped_error`] once the transfer was told to stop, which makes the HTTP client drop the
//! request.

use std::io::{self, Read};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use bsp_i18n::Kept;
use bsp_model::time::Clock;

use crate::wait::Wait;

/// How far a transfer is, read by the uploader's status and the app's progress bar from
/// another thread.
#[derive(Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
    /// Every byte handed to the target, also those of a piece that failed and went again: what
    /// left this PC, which `done` forgets on a `take_back`.
    sent: AtomicU64,
    problem: Mutex<Option<Kept>>,
    /// Hears the bytes done and the total after every change ([`Progress::telling`]).
    told: Option<Told>,
}

/// Hears how far a transfer is, on the threads that move its bytes.
pub type Told = Box<dyn Fn(u64, u64) + Send + Sync>;

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    /// A progress that tells `told` how far it is after every change, for a job that shows it
    /// without a look of its own.
    pub fn telling(told: Told) -> Self {
        Self { told: Some(told), ..Self::default() }
    }

    fn tell(&self) {
        if let Some(told) = &self.told {
            let (done, total) = self.bytes();
            told(done, total);
        }
    }

    /// Bytes moved so far, and the bytes of the whole transfer. A part that came over its second
    /// connection counts twice for the moment its first one takes to end.
    pub fn bytes(&self) -> (u64, u64) {
        let (done, total) = (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed));
        // None is said before a transfer began.
        (if total == 0 { done } else { done.min(total) }, total)
    }

    /// Bytes handed to the target since this progress was made, and those a download brought over the line. It
    /// only rises: a piece that failed and is sent again counts twice, as it crossed the line twice. The
    /// quiet-line rule takes the difference between two samples as the uploader's own traffic
    /// (`crate::gate::QuietLine::observe`).
    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// The failure the transfer is waiting out, in words; `None` while it runs.
    pub fn problem(&self) -> Option<Kept> {
        self.problem.lock().map_or(None, |problem| problem.clone())
    }

    pub fn begin(&self, done: u64, total: u64) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.tell();
    }

    /// The transfer has `bytes` more to move than [`Self::begin`] said.
    pub(crate) fn more(&self, bytes: u64) {
        self.total.fetch_add(bytes, Ordering::Relaxed);
        self.tell();
    }

    /// Bytes of the transfer crossed the line and are there.
    pub fn add(&self, bytes: u64) {
        self.sent.fetch_add(bytes, Ordering::Relaxed);
        self.came(bytes);
    }

    /// Bytes crossed the line that count only once the piece they are of is there.
    pub(crate) fn went(&self, bytes: u64) {
        self.sent.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Bytes of the transfer are there that [`Self::went`] before.
    pub(crate) fn came(&self, bytes: u64) {
        self.done.fetch_add(bytes, Ordering::Relaxed);
        self.tell();
    }

    /// Takes back the bytes of a piece that failed and goes up again.
    pub fn take_back(&self, bytes: u64) {
        let _before = self.done.try_update(Ordering::Relaxed, Ordering::Relaxed, |done| {
            Some(done.saturating_sub(bytes))
        });
        self.tell();
    }

    pub fn set_problem(&self, problem: Option<Kept>) {
        let Ok(mut held) = self.problem.lock() else { return };
        if *held != problem {
            *held = problem;
            drop(held);
            self.tell();
        }
    }
}

/// The clock of a transfer and its stop.
#[derive(Clone, Copy)]
pub struct Pace<'a> {
    pub clock: &'a dyn Clock,
    pub wait: &'a dyn Wait,
}

impl<'a> Pace<'a> {
    pub const fn new(clock: &'a dyn Clock, wait: &'a dyn Wait) -> Self {
        Self { clock, wait }
    }
}

/// A reader that is counted and can be stopped (module doc, The reader).
pub struct Watched<'a, R> {
    inner: R,
    pace: &'a Pace<'a>,
    progress: &'a Progress,
    passed: u64,
    /// Its bytes are sent beside the others and count as moved only once they are all there.
    is_beside: bool,
}

impl<'a, R: Read> Watched<'a, R> {
    pub const fn new(inner: R, pace: &'a Pace<'a>, progress: &'a Progress) -> Self {
        Self { inner, pace, progress, passed: 0, is_beside: false }
    }

    /// The same for a piece that goes a second time, while its first connection still counts.
    pub(crate) fn beside(inner: R, pace: &'a Pace<'a>, progress: &'a Progress) -> Self {
        Self { is_beside: true, ..Self::new(inner, pace, progress) }
    }

    /// Bytes this reader passed on so far: what a piece that failed takes back from the
    /// progress, whatever the pieces beside it counted meanwhile.
    pub const fn passed(&self) -> u64 {
        self.passed
    }

    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: Read> Read for Watched<'_, R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.pace.wait.stopped() {
            return Err(stopped_error());
        }
        let read = self.inner.read(into)?;
        let passed = u64::try_from(read).unwrap_or(0);
        self.passed += passed;
        if self.is_beside {
            self.progress.went(passed);
        } else {
            self.progress.add(passed);
        }
        Ok(read)
    }
}

/// The error of a read that was told to stop. Not `Interrupted`: a reader's caller tries
/// that kind again.
pub fn stopped_error() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, Stopped)
}

/// Whether `error` is [`stopped_error`].
pub fn is_stopped(error: &io::Error) -> bool {
    error.get_ref().and_then(|inner| inner.downcast_ref::<Stopped>()).is_some()
}

#[derive(Debug)]
struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the transfer was told to stop")
    }
}

impl std::error::Error for Stopped {}

#[cfg(test)]
#[path = "pace_tests.rs"]
mod tests;
