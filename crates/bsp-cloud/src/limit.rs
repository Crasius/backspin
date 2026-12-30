//! The user's limits on the line: one for everything that goes up and one for everything that comes
//! down ([`Limits`]).
//!
//! # Where it is paid
//! At the socket (`crate::http::connection`) and at the writes to a share, so the bytes that count
//! are those on the line: headers, encryption and what goes twice too, whoever sends them. Nothing
//! else slows a transfer, and without a limit a call costs one look at a number.
//!
//! # How it is kept
//! A [`Limit`] knows the moment the line is free again. A payer moves it on by the time its bytes
//! take and waits until the moment it found there, so payers go one after another in the order they
//! came and the sum keeps the rate however many they are. A payer asks for [`Limit::at_once`] at
//! most, a hundredth of a second of the rate: a small change of the queue, and a line that a call
//! beside it can use in between.
//!
//! The moment may lie [`BEHIND`] in the past: a thread that Windows wakes late, by up to a sixteenth
//! of a second, catches up with the next payments. That is also the most that goes at once after a
//! rest.
//!
//! # A change
//! [`Limit::set`] starts the count anew and wakes every payer, which pays again at the new rate. No
//! transfer stops for it.
//!
//! # A stop
//! A payer looks at its own stop each time it is woken; whoever stops one calls [`Limit::wake`].

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use bsp_model::time::{Clock, QpcClock, TimeSpan, Timestamp};
use bsp_model::units::Bitrate;

use crate::wait::Timing;

/// The share of a second a payer takes at once (module doc; our own).
const SHARE: u64 = 100;
/// The least a payer takes at once: three packets (our own).
const LEAST: u64 = 4 << 10;
/// How far the line may be behind its rate (module doc; our own).
const BEHIND: TimeSpan = TimeSpan::from_millis(60);

const HNS_PER_SEC: u128 = 10_000_000;

/// Both directions (module doc); cheap to clone.
#[derive(Clone)]
pub struct Limits {
    pub up: Arc<Limit>,
    pub down: Arc<Limit>,
    /// What each place's settings ask for ([`Limits::holds_uploads`]).
    asked: Arc<Mutex<BTreeMap<String, Bitrate>>>,
}

impl Default for Limits {
    /// No limit, on the clock of this PC.
    fn default() -> Self {
        Self::on(&(Arc::new(QpcClock) as Arc<dyn Clock>), &Timing::real())
    }
}

impl Limits {
    /// No limit yet, on `clock`; waits follow `timing`.
    pub fn on(clock: &Arc<dyn Clock>, timing: &Timing) -> Self {
        let one = || Limit::on(Arc::clone(clock), timing);
        Self { up: one(), down: one(), asked: Arc::default() }
    }

    /// The settings of `place` hold uploads to `rate` from now on, `None` for no limit. The line is
    /// one, so the lowest rate of all places holds for everything that goes up.
    pub fn holds_uploads(&self, place: &str, rate: Option<Bitrate>) {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        match rate {
            Some(rate) => asked.insert(place.to_owned(), rate),
            None => asked.remove(place),
        };
        self.up.set(asked.values().min().copied());
    }

    /// Makes every payer look at its stop.
    pub fn wake(&self) {
        self.up.wake();
        self.down.wake();
    }
}

/// One direction (module doc).
pub struct Limit {
    /// Bytes a second; 0 without a limit.
    rate: AtomicU64,
    line: Mutex<Line>,
    /// Notified by a change, by [`Limit::wake`] and by every step of a stepped clock.
    changed: Condvar,
    clock: Arc<dyn Clock>,
    timing: Timing,
}

#[derive(Default)]
struct Line {
    /// When it is free again; none before the first payment of a rate.
    free: Option<Timestamp>,
    /// Rises with every change of the rate.
    change: u64,
}

impl Limit {
    fn on(clock: Arc<dyn Clock>, timing: &Timing) -> Arc<Self> {
        let own = Arc::new(Self {
            rate: AtomicU64::new(0),
            line: Mutex::default(),
            changed: Condvar::new(),
            clock,
            timing: timing.clone(),
        });
        timing.on_step(&own, Self::wake);
        own
    }

    fn line(&self) -> MutexGuard<'_, Line> {
        // Whoever panicked with it left a moment and a number, both whole.
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn rate(&self) -> Option<u64> {
        Some(self.rate.load(Ordering::Relaxed)).filter(|rate| *rate > 0)
    }

    /// Holds the line to `rate` from now on (module doc, A change).
    pub fn set(&self, rate: Option<Bitrate>) {
        let rate = rate.map_or(0, |rate| u64::from(rate.as_bps() / 8).max(1));
        let mut line = self.line();
        if self.rate.swap(rate, Ordering::Relaxed) == rate {
            return;
        }
        *line = Line { free: None, change: line.change + 1 };
        drop(line);
        self.changed.notify_all();
    }

    /// Makes every payer look at its stop. It takes the lock, so a payer between its look and its
    /// sleep misses nothing.
    pub fn wake(&self) {
        let _held = self.line();
        self.changed.notify_all();
    }

    /// The most bytes one payment is for (module doc).
    pub fn at_once(&self) -> usize {
        self.rate().map_or(usize::MAX, |rate| {
            usize::try_from((rate / SHARE).max(LEAST)).unwrap_or(usize::MAX)
        })
    }

    /// Pays for `bytes` and waits until they may go; `false` when `is_stopped` says so first.
    pub fn pay(&self, bytes: usize, is_stopped: &dyn Fn() -> bool) -> bool {
        if self.rate().is_none() || bytes == 0 {
            return true;
        }
        let mut line = self.line();
        loop {
            let Some(rate) = self.rate() else { return true };
            let (now, change) = (self.clock.now(), line.change);
            let earliest = now - BEHIND;
            let from = line.free.map_or(earliest, |free| free.max(earliest));
            line.free = Some(from + takes(bytes, rate));
            // Until its turn comes, or the count began anew.
            while line.change == change {
                let left = from.since(self.clock.now());
                if left.as_hns() <= 0 {
                    return true;
                }
                if is_stopped() {
                    return false;
                }
                line = match self.timing.real_wait(left) {
                    Some(left) => {
                        let woken = self.changed.wait_timeout(line, left);
                        woken.unwrap_or_else(PoisonError::into_inner).0
                    }
                    None => self.changed.wait(line).unwrap_or_else(PoisonError::into_inner),
                };
            }
        }
    }
}

/// The time `bytes` take at `rate` bytes a second.
fn takes(bytes: usize, rate: u64) -> TimeSpan {
    let bytes = u128::try_from(bytes).unwrap_or(u128::MAX);
    let hns = bytes.saturating_mul(HNS_PER_SEC).div_ceil(u128::from(rate.max(1)));
    TimeSpan::from_hns(i64::try_from(hns).unwrap_or(i64::MAX))
}

#[cfg(test)]
#[path = "limit_tests.rs"]
mod tests;
