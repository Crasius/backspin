//! Test-only evidence of the frame path, per arrival: every capture callback, every arrival at
//! the pacer and every decision, with its stamps. The end-to-end check starts it to tell where a
//! duplicated or skipped frame came from. Off unless a test starts it with its engine's clock; a
//! started trace fills a buffer reserved up front and drops what does not fit, so it allocates
//! nothing on the path.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_model::time::{Clock, Timestamp};

use crate::clock::SharedClock;

/// One step of the frame path.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    /// The WGC callback got a frame stamped `stamp`, at `at`.
    Captured { stamp: Timestamp, at: Timestamp },
    /// The conversion thread pushed arrival `seq`, stamped `stamp`, into the pacer at `at`.
    Arrived { seq: u64, stamp: Timestamp, at: Timestamp },
    /// The pacer's tick at `at` decided the events recorded since the last arrival.
    Ticked { at: Timestamp },
    /// Slot `slot`, stamped `pts`, shows arrival `seq`; `repeat` when it shows it again.
    Shown { slot: u64, pts: Timestamp, seq: u64, repeat: bool },
    /// Arrival `seq` was paced out.
    Dropped { seq: u64 },
}

/// A started trace: the clock of its stamps and its events.
struct Trace {
    clock: SharedClock,
    events: Vec<Event>,
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);

fn trace() -> MutexGuard<'static, Option<Trace>> {
    TRACE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts a trace with room for `capacity` events, stamped by `clock`.
pub(crate) fn start(capacity: usize, clock: SharedClock) {
    *trace() = Some(Trace { clock, events: Vec::with_capacity(capacity) });
}

/// Ends the trace and returns its events.
pub(crate) fn take() -> Vec<Event> {
    trace().take().map(|trace| trace.events).unwrap_or_default()
}

/// Records the event `of` makes of the trace's time now, while a trace runs.
pub(crate) fn record(of: impl FnOnce(Timestamp) -> Event) {
    if let Some(Trace { clock, events }) = trace().as_mut()
        && events.len() < events.capacity()
    {
        events.push(of(clock.now()));
    }
}
