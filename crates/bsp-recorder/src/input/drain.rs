//! The drain: while input is kept, the window thread no longer wakes for every Raw
//! Input report. It reads every queued report once per [`DRAIN_PERIOD`] and gives each a stamp
//! on the recording clock; the `bsp-analog` thread reads its keyboard the same way
//! (`crate::input::analog`).
//!
//! - **Why.** A thread's wake-up costs 5 to 13 µs, whatever it then does, and a report's own
//!   work 2 ns: one wake-up per report is 1.3 % of a core for a 1 kHz mouse
//!   and 7 % for an 8 kHz one. One wake-up per period costs the same at every polling rate.
//! - **Stamps.** Neither a Raw Input report nor a HID report carries a time, and a drained one
//!   was not seen when it arrived. [`spread`] places the reports of one drain evenly over the
//!   time since the drain before it, the last one at the drain itself, in the order they were
//!   queued. A stamp is therefore late or early by less than that time, the sums are exact, and
//!   a steady stream fills the same 1 ms bins as before. Video frames are 4 to 17 ms apart, so
//!   a period of 2 ms stays well inside one frame.
//! - **Rest** ([`Rest`]). After [`REST_AFTER`] drains in a row that brought nothing the timer
//!   stops, and the next report wakes the thread as a message would. Before that report is read,
//!   the thread looks which window is in front, so the first input after a pause is never kept
//!   for a game the user has left meanwhile. The stamps of that drain start at the wake-up
//!   ([`super::InputCapture::woke`]), not at the drain before the pause. A mouse of 125 Hz
//!   reports every 8 ms and never lets the timer rest while it moves.
//! - **Capacity (RS-ENG-03).** A [`RawBatch`] is made once and holds what one read of the
//!   queue can bring ([`RawQueue::capacity`]); the window thread reads again while a read says
//!   that more waits, and those later reads of one drain stamp their reports at the drain's own
//!   time. Nothing is dropped here: what does not fit stays queued for the next read.

use std::io;
use std::time::Duration;

use bsp_model::time::{TimeSpan, Timestamp};

use super::{RawKey, RawMouse};

/// The time between two drains (ours). Chosen from the feed's measured numbers:
/// the cost is the wake-ups, 500 a second, and a gap between two stamps stays
/// below the period plus one bin.
pub const DRAIN_PERIOD: Duration = Duration::from_millis(2);

/// The drains in a row without a report after which the timer rests (ours): 16 ms.
const REST_AFTER: u32 = 8;

/// When the drain's timer runs (module doc, Rest).
#[derive(Debug, Default)]
pub(crate) struct Rest {
    empty: u32,
}

impl Rest {
    /// A drain brought `reports`; true when the timer has nothing to wake for any more.
    pub(crate) const fn drained(&mut self, reports: usize) -> bool {
        self.empty = if reports == 0 { self.empty + 1 } else { 0 };
        self.empty >= REST_AFTER
    }

    /// The timer runs again.
    pub(crate) const fn over(&mut self) {
        self.empty = 0;
    }
}

/// The stamp of report `index` of `count` reports that came between `from` and `to`: evenly
/// spread, the last one at `to` (module doc, Stamps). A `from` after `to` stamps all at `to`.
pub(crate) fn spread(from: Timestamp, to: Timestamp, index: usize, count: usize) -> Timestamp {
    let span = to.since(from).as_hns().max(0);
    let place = i64::try_from(index.saturating_add(1)).unwrap_or(i64::MAX);
    let count = i64::try_from(count.max(1)).unwrap_or(i64::MAX);
    let behind = span - span.saturating_mul(place.min(count)) / count;
    to - TimeSpan::from_hns(behind)
}

/// One Raw Input report as a drain reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawReport {
    Mouse(RawMouse),
    Key(RawKey),
}

/// The reports of one read of the queue, oldest first; made once (module doc, Capacity).
#[derive(Debug)]
pub struct RawBatch {
    reports: Box<[RawReport]>,
    len: usize,
}

impl RawBatch {
    /// An empty batch with room for `capacity` reports.
    pub fn new(capacity: usize) -> Self {
        let empty = RawReport::Mouse(RawMouse::default());
        Self { reports: vec![empty; capacity].into_boxed_slice(), len: 0 }
    }

    pub const fn clear(&mut self) {
        self.len = 0;
    }

    /// Adds `report`; false when the batch is full and the report was not taken.
    pub fn push(&mut self, report: RawReport) -> bool {
        let Some(slot) = self.reports.get_mut(self.len) else { return false };
        *slot = report;
        self.len += 1;
        true
    }

    pub const fn is_full(&self) -> bool {
        self.len == self.reports.len()
    }

    /// The reports it holds, oldest first.
    pub fn reports(&self) -> &[RawReport] {
        self.reports.get(..self.len).unwrap_or_default()
    }
}

/// The calling thread's queue of Raw Input reports: Windows' in the recorder
/// (`GetRawInputBuffer`; `crate::platform`, raw), a fake in the tests.
pub trait RawQueue {
    /// The most reports one [`Self::read`] can bring.
    fn capacity(&self) -> usize;

    /// Takes the queued reports into the empty `batch`, oldest first; true when more may wait.
    /// An error means the queue cannot be read this way at all.
    fn read(&mut self, batch: &mut RawBatch) -> io::Result<bool>;

    /// Whether a report waits to be read.
    fn waits(&mut self) -> bool;
}

/// What a session's drains counted; part of its line in the log file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrainStats {
    /// Reads of the queue, the empty ones included.
    pub drains: u64,
    /// How often a report ended the timer's rest.
    pub rests: u64,
    /// The most reports one read brought.
    pub largest: u64,
    /// Mouse reports that came as a message of their own while the game was in front: before
    /// the first drain, or because the queue did not hold them back.
    pub by_message: u64,
    /// Wake-ups for a message that was not there. Raw Input that wakes the thread although the
    /// wait leaves it out shows here.
    pub idle_wakes: u64,
}
