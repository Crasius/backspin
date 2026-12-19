//! GPU time of a pass from timestamp queries (PL-07: the conversion's budget is 300 us per frame;
//! DT-04: the region pass's is 100 us per tick).
//!
//! A ring of [`TIMER_SLOTS`] query sets, each a disjoint query around two timestamps. A pass is
//! bracketed by [`GpuTimer::begin`] and [`GpuTimer::end`]; [`GpuTimer::poll`] harvests finished
//! sets oldest first without flushing or waiting, so a measurement arrives a few frames late and
//! costs the CPU nothing. When every set is still in flight the oldest is restarted (its sample is
//! lost and counted in [`GpuTimer::overwritten`]); a set whose GPU clock changed in between is
//! discarded and counted in [`GpuTimer::disjoint`].

use crate::error::GpuError;
use crate::pending::PendingRing;
use crate::platform::GpuDevice;
use crate::platform::timer::{Measured, TimerQueries};

/// Query sets in flight at most: about four frames of latency before a sample is lost.
pub const TIMER_SLOTS: usize = 4;

/// Mean GPU time of one pass (module doc).
pub struct GpuTimer {
    queries: [TimerQueries; TIMER_SLOTS],
    pending: PendingRing<(), TIMER_SLOTS>,
    open: Option<usize>,
    total_nanos: u64,
    samples: u32,
    disjoint: u64,
}

impl GpuTimer {
    pub fn new(device: &GpuDevice) -> Result<Self, GpuError> {
        let queries = [
            TimerQueries::new(device)?,
            TimerQueries::new(device)?,
            TimerQueries::new(device)?,
            TimerQueries::new(device)?,
        ];
        Ok(Self {
            queries,
            pending: PendingRing::new(),
            open: None,
            total_nanos: 0,
            samples: 0,
            disjoint: 0,
        })
    }

    /// Starts timing the commands that follow; a second `begin` before `end` is ignored.
    pub fn begin(&mut self, device: &GpuDevice) {
        if self.open.is_some() {
            return;
        }
        let slot = self.pending.push(());
        if let Some(queries) = self.queries.get(slot) {
            queries.begin(device);
            self.open = Some(slot);
        }
    }

    /// Stops timing; does nothing without a `begin`.
    pub fn end(&mut self, device: &GpuDevice) {
        let Some(slot) = self.open.take() else { return };
        if let Some(queries) = self.queries.get(slot) {
            queries.end(device);
        }
    }

    /// Adds every finished measurement to the mean, oldest first; never waits.
    pub fn poll(&mut self, device: &GpuDevice) -> Result<(), GpuError> {
        if self.open.is_some() {
            return Ok(());
        }
        while let Some((slot, ())) = self.pending.oldest() {
            let Some(queries) = self.queries.get(slot) else { break };
            match queries.read(device)? {
                None => break,
                Some(Measured::Nanos(nanos)) => {
                    self.total_nanos = self.total_nanos.saturating_add(nanos);
                    self.samples = self.samples.saturating_add(1);
                }
                Some(Measured::Disjoint) => self.disjoint += 1,
            }
            self.pending.complete(slot);
        }
        Ok(())
    }

    /// The mean of the samples since the last call, rounded up to whole microseconds (a budget
    /// check never reads low), and starts a new window; `None` when no sample arrived.
    pub fn take_mean_us(&mut self) -> Option<u32> {
        if self.samples == 0 {
            return None;
        }
        let mean_nanos = self.total_nanos / u64::from(self.samples);
        self.total_nanos = 0;
        self.samples = 0;
        Some(u32::try_from(mean_nanos.div_ceil(1000)).unwrap_or(u32::MAX))
    }

    /// Samples lost because every query set was still in flight.
    pub fn overwritten(&self) -> u64 {
        self.pending.dropped()
    }

    /// Samples discarded because the GPU clock changed during them.
    pub fn disjoint(&self) -> u64 {
        self.disjoint
    }
}
