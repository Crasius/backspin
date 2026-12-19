//! The stage counters behind [`PipelineStats`] (PL-02, PL-09). Each pipeline thread adds to its
//! own atomics; the control thread reads them once a second. All counters only grow, across
//! sessions, from the engine's start.
//!
//! `frames_dropped` sums every loss after capture (the capture pool or hand-off, a failed copy or
//! conversion, the output pool, the encode hand-off, NVENC `Busy`), so it stays the single number
//! that must be 0. `frames_paced_out` is the pacer's dropped plus late arrivals. `audio_glitches`
//! sums the audio queues' lost chunks and the capture timelines' discontinuities, resyncs and
//! device losses. `detector_results_lost` sums the detector's overwritten read-backs and the
//! events a full control channel dropped; `detect_tick_us` is the slowest tick of the last second,
//! the GPU times are means (`crate::detect`, Cost). The replay buffer's fill and its SSD mode's
//! counters come from the session's ring ([`OuterStats`]) and start over with a new session.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use bsp_model::stats::PipelineStats;
use bsp_model::time::TimeSpan;
use bsp_model::units::ByteSize;
use bsp_ring::RingStats;

/// The counters every pipeline thread writes (relaxed: each is a statistic, not a signal).
#[derive(Debug, Default)]
pub(crate) struct StageCounters {
    pub(crate) captured: AtomicU64,
    pub(crate) duplicated: AtomicU64,
    pub(crate) paced_out: AtomicU64,
    pub(crate) dropped: AtomicU64,
    pub(crate) encoded: AtomicU64,
    pub(crate) encoder_queue_max: AtomicU32,
    pub(crate) convert_gpu_us: AtomicU32,
    pub(crate) encode_latency_us: AtomicU32,
    pub(crate) audio_glitches: AtomicU64,
    pub(crate) clips_saved: AtomicU64,
    pub(crate) detector_events: AtomicU64,
    pub(crate) detect_gpu_us: AtomicU32,
    pub(crate) detect_tick_us: AtomicU32,
    pub(crate) detector_results_lost: AtomicU64,
}

/// What the control thread reads from the ring: its fill now and its counters of the session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OuterStats {
    pub(crate) buffer_span: TimeSpan,
    pub(crate) buffer_bytes: ByteSize,
    pub(crate) ring: RingStats,
}

impl StageCounters {
    pub(crate) fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Ordering::Relaxed);
    }

    pub(crate) fn bump(counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn set(gauge: &AtomicU32, value: u32) {
        gauge.store(value, Ordering::Relaxed);
    }

    pub(crate) fn raise(gauge: &AtomicU32, value: u32) {
        gauge.fetch_max(value, Ordering::Relaxed);
    }

    /// Every field of [`PipelineStats`].
    pub(crate) fn snapshot(&self, outer: OuterStats) -> PipelineStats {
        let read = |c: &AtomicU64| c.load(Ordering::Relaxed);
        let gauge = |g: &AtomicU32| g.load(Ordering::Relaxed);
        let ring = outer.ring;
        PipelineStats {
            frames_captured: read(&self.captured),
            frames_duplicated: read(&self.duplicated),
            frames_paced_out: read(&self.paced_out),
            frames_dropped: read(&self.dropped),
            frames_encoded: read(&self.encoded),
            encoder_queue_max: gauge(&self.encoder_queue_max),
            convert_gpu_us: gauge(&self.convert_gpu_us),
            encode_latency_us: gauge(&self.encode_latency_us),
            audio_glitches: read(&self.audio_glitches),
            buffer_span: outer.buffer_span,
            buffer_bytes: outer.buffer_bytes,
            buffer_blocks_spilled: narrow(ring.blocks_spilled),
            buffer_blocks_kept_in_ram: narrow(ring.blocks_kept_in_ram),
            buffer_slots_exhausted: narrow(ring.slots_exhausted),
            buffer_spill_write_us: micros(ring.mean_write()),
            buffer_spill_write_max_us: micros(ring.spill_write_max),
            clips_saved: read(&self.clips_saved),
            detector_events: read(&self.detector_events),
            detect_gpu_us: gauge(&self.detect_gpu_us),
            detect_tick_us: gauge(&self.detect_tick_us),
            detector_results_lost: read(&self.detector_results_lost),
        }
    }
}

/// A session's count as the stats carry it, at most `u32::MAX`.
fn narrow(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// `span` in whole microseconds, at most `u32::MAX` (71 minutes).
fn micros(span: TimeSpan) -> u32 {
    u32::try_from(span.as_hns() / 10).unwrap_or(u32::MAX)
}
