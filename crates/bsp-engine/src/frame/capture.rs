//! The WGC callback (crate doc, Threads): each frame goes to the video thread with its QPC stamp
//! as the surface WGC composed it on. Nothing here waits, and nothing here is work for the card; a
//! frame that cannot be read or that pushes out an older one is counted as dropped.
//!
//! - **The surface itself, no copy.** A copy is a render packet of its own on the engine the game
//!   draws with, beside the one of the conversion: at 1440p and 144 fps the recorder submitted 2.00
//!   packets a frame there with it and 0.99 without, and took 111 us of the engine's time a frame
//!   against 90 \[measured: `e2e_each_part_prints_what_it_submits`\]. It also was a set of
//!   textures of the frame's size. So the surface stays out of WGC's pool until the conversion
//!   read it ([`CaptureLease`]), and the pool has as many buffers as frames can be on the way and
//!   one for WGC to compose into ([`CAPTURE_BUFFERS`]).
//! - **Depth.** The video thread is late when the processors or the card are busy, and WGC then
//!   often brings several frames at once. In 5 end-to-end runs on a PC at 70 to 100 % load it was
//!   away from the hand-off for up to 91 ms; against its absences a hand-off of two frames loses
//!   7 of 4,180 at 60 fps and 88 of 10,032 at 144, one of four 1 and 21 \[measured\]. A surface
//!   more costs its memory and no work.
//! - **Views.** The passes read a surface through a view. WGC hands out the same few surfaces in
//!   turn, so [`CaptureSink`] keeps a view for each: at most [`CAPTURE_BUFFERS`], all let go when
//!   the picture's size or format changes or another surface than these comes. They go with the
//!   sink, so a parked session keeps none.
//! - **Size and colour.** A content that changes its size and a rebuild of the session
//!   (`bsp_capture::CaptureSession::rebuild`) that finds the display's colour mode changed bring
//!   surfaces of another size or format; those on the way keep theirs. Each frame carries its
//!   format with the display's levels to the video thread, whose passes tone-map an HDR frame to
//!   SDR.

use std::sync::Arc;

use bsp_capture::{CaptureBuffer, CapturedFrame};
use bsp_gpu::{CaptureTexture, GpuDevice, GpuError};
use bsp_model::time::Timestamp;
use bsp_model::units::FrameSize;

use crate::frame::handoff::HandOff;
use crate::stats::StageCounters;

/// Frames the capture hand-off holds (module doc, Depth).
pub(crate) const CAPTURE_DEPTH: usize = 4;
/// WGC's buffers: four in the hand-off, two in the pacer (`frame::pacing`, Arrivals) and one WGC
/// composes into.
pub(crate) const CAPTURE_BUFFERS: u32 = 7;

/// A captured frame on its way to the conversion. Its buffer goes back to WGC when this drops.
pub(crate) struct CaptureLease {
    view: Arc<CaptureTexture>,
    _buffer: CaptureBuffer,
}

impl CaptureLease {
    pub(crate) fn texture(&self) -> &CaptureTexture {
        &self.view
    }

    /// The picture's size.
    pub(crate) fn size(&self) -> FrameSize {
        self.view.size()
    }
}

/// A frame as the capture hands it on, and when it was captured.
pub(crate) type Arrival = (CaptureLease, Timestamp);
pub(crate) type CaptureHandOff = HandOff<Arrival, CAPTURE_DEPTH>;

/// The state the WGC callback owns.
pub(crate) struct CaptureSink {
    device: Arc<GpuDevice>,
    /// The views of WGC's surfaces (module doc, Views).
    views: Vec<Arc<CaptureTexture>>,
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
        let views = Vec::with_capacity(BUFFERS);
        Self { device, views, out, counters, logged: false }
    }

    pub(crate) fn on_frame(&mut self, frame: CapturedFrame) {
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
        let view = match self.view(&frame) {
            Ok(view) => view,
            Err(error) => {
                self.log_once(&error);
                StageCounters::bump(&self.counters.dropped);
                return;
            }
        };
        let lease = CaptureLease { view, _buffer: frame.buffer };
        if let Some(evicted) = self.out.push((lease, frame.time)) {
            StageCounters::bump(&self.counters.dropped);
            drop(evicted);
        }
    }

    /// The view of the frame's surface, kept or new (module doc, Views).
    fn view(&mut self, frame: &CapturedFrame) -> Result<Arc<CaptureTexture>, GpuError> {
        let CapturedFrame { ref buffer, size, format, .. } = *frame;
        if self.views.first().is_some_and(|view| view.format() != format || view.size() != size) {
            tracing::info!("the capture is now {size} in {format:?}");
            self.views.clear();
        }
        if let Some(view) = self.views.iter().find(|view| view.texture() == buffer.texture()) {
            return Ok(Arc::clone(view));
        }
        if self.views.len() == BUFFERS {
            self.views.clear();
        }
        let view =
            Arc::new(CaptureTexture::of_surface(&self.device, buffer.texture(), size, format)?);
        self.views.push(Arc::clone(&view));
        Ok(view)
    }

    fn log_once(&mut self, error: &GpuError) {
        if !self.logged {
            self.logged = true;
            tracing::warn!(
                "a captured frame is not readable (later ones are only counted): {error}"
            );
        }
    }
}

/// [`CAPTURE_BUFFERS`] as a length.
const BUFFERS: usize = CAPTURE_BUFFERS as usize;

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
