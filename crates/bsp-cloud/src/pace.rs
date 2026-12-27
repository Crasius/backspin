//! The rate limit: a token bucket around a `Read` (`docs/architecture.md`, Cloud, The gates,
//! Rate).
//!
//! # The bucket
//! [`TokenBucket`] fills with the user's rate in bytes per second and holds at most
//! `BURST` of it, so after a pause the upload does not send a burst that the line's other
//! users would feel. A taker asks for bytes and gets what is there, or the time until one
//! `QUANTUM` of the rate has filled (its wish, when that is more, up to `MIN_QUANTUM` at
//! a low rate). The quantum bounds the wake-ups: a paced transfer wakes about 20 times a
//! second whatever its rate and however small its reads, and each wake-up moves a twentieth
//! of a second of bytes (PL-07: the uploader's thread stays cheap).
//!
//! The fill is kept in bytes times 100 ns, so no rounding of a rate that does not divide a
//! tick drifts the average: over any span the bucket grants the rate times the span, plus at
//! most the burst.
//!
//! # The reader
//! [`Paced`] takes its bytes from the bucket before it reads them from the inner reader and
//! gives back what the reader did not fill. Its wait goes through [`Wait`], so a stop ends it;
//! a stopped read fails with [`stopped_error`], which makes the HTTP client drop the request.
//! It counts what it passed on into the transfer's [`Progress`].
//!
//! Without a rate ([`Pace::free`]) the reader only counts and checks the stop.
//!
//! # One budget
//! Uploads run side by side, clips and the parts of each (`crate::transfer::lanes`), and the
//! user's rate is one limit on all of them. So the bucket lives in a [`Budget`] that every
//! pace of a process shares ([`Pace::sharing`]): each connection takes its bytes from the same
//! bucket, and the sum stays at the rate however many there are. Each pace keeps its own
//! [`Wait`], so one clip stops without the others.

use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bsp_i18n::Kept;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use crate::wait::Wait;

/// The bucket's size as a share of a second of the rate: a tenth (our own).
const BURST: u64 = 10;
/// The share of a second a taker waits for at most: a twentieth (our own).
const QUANTUM: u64 = 20;
/// The smallest quantum, so a low rate still moves whole packets (our own).
const MIN_QUANTUM: u64 = 4 * 1024;
/// Bytes a reader without a rate passes per read at most, so it sees a stop soon (our own).
const FREE_READ: usize = 1 << 20;

/// 100 ns units per second, as the factor of the fill (`bsp_model::time::HNS_PER_SEC`).
const HNS: u128 = 10_000_000;

/// A token bucket in bytes (module doc, The bucket).
#[derive(Debug)]
pub struct TokenBucket {
    /// Bytes per second.
    rate: u64,
    /// The fill in bytes times 100 ns.
    fill: u128,
    filled_at: Timestamp,
}

impl TokenBucket {
    /// An empty bucket for `rate` at `now`.
    pub fn new(rate: Bitrate, now: Timestamp) -> Self {
        Self { rate: u64::from(rate.as_bps() / 8).max(1), fill: 0, filled_at: now }
    }

    /// Bytes per second.
    pub const fn rate(&self) -> u64 {
        self.rate
    }

    fn quantum(&self) -> u64 {
        (self.rate / QUANTUM).max(MIN_QUANTUM)
    }

    fn refill(&mut self, now: Timestamp) {
        let elapsed = u128::try_from(now.since(self.filled_at).as_hns()).unwrap_or(0);
        let burst = u128::from((self.rate / BURST).max(self.quantum())) * HNS;
        self.fill = (self.fill + u128::from(self.rate) * elapsed).min(burst);
        self.filled_at = self.filled_at.max(now);
    }

    /// Up to `want` bytes, or how long to wait for them (module doc, The bucket).
    pub fn take(&mut self, want: u64, now: Timestamp) -> Result<u64, TimeSpan> {
        self.refill(now);
        let there = u64::try_from(self.fill / HNS).unwrap_or(u64::MAX);
        let enough = want.min(self.quantum());
        if there >= enough {
            let granted = want.min(there);
            self.fill -= u128::from(granted) * HNS;
            return Ok(granted);
        }
        // A small wish waits for a twentieth of a second of the rate too, so the takes after
        // it are served from the fill without a wake-up each.
        let until = enough.max(self.rate / QUANTUM);
        let missing = u128::from(until) * HNS - self.fill;
        let hns = missing.div_ceil(u128::from(self.rate));
        Err(TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX)))
    }

    /// Returns bytes that were taken and not used.
    pub fn give_back(&mut self, bytes: u64) {
        self.fill += u128::from(bytes) * HNS;
    }
}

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

    /// Bytes moved so far, and the bytes of the whole transfer.
    pub fn bytes(&self) -> (u64, u64) {
        (self.done.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }

    /// Bytes handed to the target since this progress was made. It only rises: a piece that
    /// failed and is sent again counts twice, as it crossed the line twice. The quiet-line rule
    /// takes the difference between two samples as the uploader's own traffic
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

    pub(crate) fn add(&self, bytes: u64) {
        self.done.fetch_add(bytes, Ordering::Relaxed);
        self.sent.fetch_add(bytes, Ordering::Relaxed);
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
        if let Ok(mut held) = self.problem.lock() {
            *held = problem;
        }
    }
}

/// The user's rate as one budget for every transfer that shares it (module doc, One budget).
#[derive(Clone, Debug, Default)]
pub struct Budget(Option<Arc<Mutex<TokenBucket>>>);

impl Budget {
    /// A budget of `rate` from `now` on; `None` is no limit.
    pub fn new(rate: Option<Bitrate>, now: Timestamp) -> Self {
        Self(rate.map(|rate| Arc::new(Mutex::new(TokenBucket::new(rate, now)))))
    }
}

/// What a transfer paces itself with: the clock, the wait and the bucket, when the user set a
/// rate.
pub struct Pace<'a> {
    pub clock: &'a dyn Clock,
    pub wait: &'a dyn Wait,
    budget: Budget,
}

impl<'a> Pace<'a> {
    /// Paced at `rate` by a budget of its own; `None` is no limit.
    pub fn new(clock: &'a dyn Clock, wait: &'a dyn Wait, rate: Option<Bitrate>) -> Self {
        Self { clock, wait, budget: Budget::new(rate, clock.now()) }
    }

    /// Paced by `budget`, together with every other pace that shares it (module doc, One
    /// budget).
    pub fn sharing(clock: &'a dyn Clock, wait: &'a dyn Wait, budget: &Budget) -> Self {
        Self { clock, wait, budget: budget.clone() }
    }

    /// Without a rate limit.
    pub fn free(clock: &'a dyn Clock, wait: &'a dyn Wait) -> Self {
        Self::new(clock, wait, None)
    }

    /// The rate in bytes per second, when there is a limit.
    pub fn rate(&self) -> Option<u64> {
        let bucket = self.budget.0.as_ref()?.lock().ok()?;
        Some(bucket.rate())
    }

    /// Waits until up to `want` bytes may move and says how many; fails when stopped.
    pub fn take(&self, want: u64) -> io::Result<u64> {
        if self.wait.stopped() {
            return Err(stopped_error());
        }
        let Some(bucket) = &self.budget.0 else {
            return Ok(want);
        };
        loop {
            let now = self.clock.now();
            let asked = bucket.lock().map_err(|_| poisoned())?.take(want, now);
            match asked {
                Ok(granted) => return Ok(granted),
                Err(span) if self.wait.wait(now, span) => return Err(stopped_error()),
                Err(_) => {}
            }
        }
    }

    fn give_back(&self, bytes: u64) {
        if let Some(bucket) = &self.budget.0
            && let Ok(mut bucket) = bucket.lock()
        {
            bucket.give_back(bytes);
        }
    }
}

/// A reader held to a [`Pace`] (module doc, The reader).
pub struct Paced<'a, R> {
    inner: R,
    pace: &'a Pace<'a>,
    progress: &'a Progress,
    passed: u64,
}

impl<'a, R: Read> Paced<'a, R> {
    pub fn new(inner: R, pace: &'a Pace<'a>, progress: &'a Progress) -> Self {
        Self { inner, pace, progress, passed: 0 }
    }

    /// Bytes this reader passed on so far: what a piece that failed takes back from the
    /// progress, whatever the pieces beside it counted meanwhile.
    pub const fn passed(&self) -> u64 {
        self.passed
    }
}

impl<R: Read> Read for Paced<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min(FREE_READ);
        let granted = self.pace.take(u64::try_from(want).unwrap_or(u64::MAX))?;
        let granted = usize::try_from(granted).unwrap_or(want).min(want);
        let read = self.inner.read(buf.get_mut(..granted).unwrap_or_default());
        let used = *read.as_ref().unwrap_or(&0);
        let unused = u64::try_from(granted.saturating_sub(used)).unwrap_or(0);
        self.pace.give_back(unused);
        let used = u64::try_from(used).unwrap_or(0);
        self.passed += used;
        self.progress.add(used);
        read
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

fn poisoned() -> io::Error {
    io::Error::other("the rate limit's lock is poisoned")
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
