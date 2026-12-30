//! The WGC callback (crate doc, Threads): each frame is copied on the GPU into a pooled capture
//! texture and handed to the video thread with its QPC stamp. Nothing here waits; a frame
//! that finds no free texture, fails to copy or pushes out an older one is counted as dropped.
//!
//! The copy is kept, though converting straight from the WGC surface would skip it: it costs 4 to
//! 12 µs of GPU time from 720p to 2160p, about what the conversion costs, and a second command
//! buffer a frame cost a GPU-bound load 0.14 % of its rate, where the recorder as a whole costs it
//! about 3.7 %. Converting here would move
//! the conversion and the region pass onto WGC's thread and convert arrivals the pacer then
//! replaces. Nor can the callback skip the copy of an arrival the pacer will replace: the pacer
//! knows that only at the next arrival or its slot's close, and the surface is valid only during
//! the call (`bsp_capture` module `session`, Sink).
//!
//! The pool is created at the first frame's size and format and recreated when the content size
//! changes (bsp-gpu's `resize`); leases of the old generation stay valid until they drop. The sink
//! outlives a rebuild of the capture session (`bsp_capture::CaptureSession::rebuild`), so the
//! pool carries over; a rebuild that finds the display's colour mode changed (HDR switched, the
//! window on another display, another SDR white level: `bsp_capture` module `session`, Colour)
//! delivers frames of another format, and the first of them replaces the pool with one of that
//! format. Each texture carries its format with the display's levels to the video thread,
//! whose passes tone-map an HDR frame to SDR.

use std::sync::Arc;

use bsp_capture::CapturedFrame;
use bsp_gpu::{CapturePool, CaptureTexture, GpuDevice, GpuError, Lease};
use bsp_model::time::Timestamp;
use bsp_model::units::{CaptureFormat, FrameSize};

use crate::frame::handoff::HandOff;
use crate::stats::StageCounters;

/// Capture textures: two in the hand-off, one being converted, one being copied.
pub(crate) const CAPTURE_POOL: usize = 4;
/// Frames the capture hand-off holds.
pub(crate) const CAPTURE_DEPTH: usize = 2;

pub(crate) type CaptureLease = Lease<CaptureTexture>;
/// A frame as the capture hands it on, and when it was captured.
pub(crate) type Arrival = (CaptureLease, Timestamp);
pub(crate) type CaptureHandOff = HandOff<Arrival, CAPTURE_DEPTH>;

/// The state the WGC callback owns.
pub(crate) struct CaptureSink {
    device: Arc<GpuDevice>,
    pool: Option<CapturePool>,
    out: Arc<CaptureHandOff>,
    counters: Arc<StageCounters>,
    /// The first failure is logged; later ones are only counted.
    logged: bool,
}

impl CaptureSink {
    pub(crate) fn new(
        device: Arc<GpuDevice>,
        out: Arc<CaptureHandOff>,
        counters: Arc<StageCounters>,
    ) -> Self {
        Self { device, pool: None, out, counters, logged: false }
    }

    pub(crate) fn on_frame(&mut self, frame: &CapturedFrame<'_>) {
        #[cfg(test)]
        crate::frame::trace::record(|at| crate::frame::trace::Event::Captured {
            stamp: frame.time,
            at,
        });
        // WGC's thread reads no clock, so it checks in to the CPU meter here.
        #[cfg(test)]
        bsp_testkit::cpu::check_in(Some("WGC callback"));
        #[cfg(test)]
        let _sink = crate::stages::CAPTURE_SINK.time();
        StageCounters::bump(&self.counters.captured);
        let Some(lease) = self.lease(frame.size, frame.format) else {
            StageCounters::bump(&self.counters.dropped);
            return;
        };
        #[cfg(test)]
        let copy = crate::stages::CAPTURE_COPY.time();
        if let Err(error) = lease.texture().copy_from_surface(&self.device, frame.texture) {
            self.log_once(&error);
            StageCounters::bump(&self.counters.dropped);
            return;
        }
        #[cfg(test)]
        drop(copy);
        if let Some(evicted) = self.out.push((lease, frame.time)) {
            StageCounters::bump(&self.counters.dropped);
            drop(evicted);
        }
    }

    /// A free texture of `size` and `format`; creates, replaces or resizes the pool first.
    fn lease(&mut self, size: FrameSize, format: CaptureFormat) -> Option<CaptureLease> {
        if let Err(error) = self.fit_pool(size, format) {
            self.log_once(&error);
            return None;
        }
        self.pool.as_ref()?.acquire()
    }

    fn fit_pool(&mut self, size: FrameSize, format: CaptureFormat) -> Result<(), GpuError> {
        if let Some(pool) = self.pool.as_mut().filter(|pool| pool.format() == format) {
            return pool.resize(&self.device, size).map(drop);
        }
        if self.pool.is_some() {
            tracing::info!("the capture is now {format:?}");
        }
        self.pool = Some(CapturePool::new(&self.device, size, format, CAPTURE_POOL)?);
        Ok(())
    }

    fn log_once(&mut self, error: &GpuError) {
        if !self.logged {
            self.logged = true;
            tracing::warn!("capture copy failed (later failures are only counted): {error}");
        }
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
