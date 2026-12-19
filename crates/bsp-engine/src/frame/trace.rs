//! Test-only evidence of the frame path, per arrival: every capture callback, every arrival at
//! the pacer and every decision, with its stamps. The end-to-end check starts it to tell where a
//! duplicated or skipped frame came from. Off unless a test starts it; a started trace fills a
//! buffer reserved up front and drops what does not fit, so it allocates nothing on the path.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bsp_model::time::{Clock, QpcClock, Timestamp};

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

static TRACE: Mutex<Option<Vec<Event>>> = Mutex::new(None);

fn trace() -> MutexGuard<'static, Option<Vec<Event>>> {
    TRACE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts a trace with room for `capacity` events.
pub(crate) fn start(capacity: usize) {
    *trace() = Some(Vec::with_capacity(capacity));
}

/// Ends the trace and returns its events.
pub(crate) fn take() -> Vec<Event> {
    trace().take().unwrap_or_default()
}

pub(crate) fn record(event: Event) {
    if let Some(events) = trace().as_mut()
        && events.len() < events.capacity()
    {
        events.push(event);
    }
}

/// Now on the QPC clock, for the stamps of the trace.
pub(crate) fn now() -> Timestamp {
    QpcClock.now()
}
