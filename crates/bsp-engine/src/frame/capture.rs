//! The WGC callback (crate doc, Threads): each frame goes to the video thread with its QPC stamp
//! as the surface WGC composed it on. Nothing here waits, and nothing here is work for the card; a
//! frame that cannot be read or that pushes out an older one is counted as dropped.
//!
//! - **The surface itself, no copy.** A copy is a render packet of its own on the engine the game
//!   draws with, beside the one of the conversion: at 1440p and 144 fps the recorder submitted 2.00
//!   packets a frame there with it and 0.99 without, and took 111 us of the engine's time a frame
//!   against 93 \[measured: `e2e_each_part_prints_what_it_submits`\]. It also was a set of
//!   textures of the frame's size. So the surface stays out of WGC's pool until the card has read
//!   it ([`CaptureLease`], [`Held`]).
//! - **Given back when it was read.** A pass that is queued has read nothing yet: beside a game
//!   that fills the card it runs milliseconds later, and Windows would compose the next picture
//!   into a surface it is still to read. So a surface some pass reads waits in [`Held`] until the
//!   card is past that pass, which the video thread looks at whenever it is awake
//!   (`bsp_gpu::Reads`); one no pass read, a frame the pacer left out, goes back at once. The view
//!   it was read through goes first: a view is made for each frame, 4 us of the callback, because
//!   one kept from frame to frame would hold the surface while it is WGC's.
//! - **Depth.** The video thread is late when the processors or the card are busy, and WGC then
//!   often brings several frames at once. In 5 end-to-end runs on a PC at 70 to 100 % load it was
//!   away from the hand-off for up to 91 ms; against its absences a hand-off of two frames loses
//!   7 of 4,180 at 60 fps and 88 of 10,032 at 144, one of four 1 and 21 \[measured\]. A surface
//!   more costs its memory and no work.
//! - **Buffers.** Three are out at 99 % of the frames, a new one's own included: the one the pacer
//!   decides on with it and the one the card reads. Beside a load that fills the card it is four at
//!   3 to 8 % and more at 1 %, most of them while the encoder starts \[measured at 1440p and
//!   144 fps: `e2e_each_part_prints_what_it_costs_a_load`\]. So four would do while nothing is
//!   late, and the three on top are for the absences of the video thread.
//! - **A surface that may not be read.** No document promises that a shader may read a surface of
//!   the pool. One that refuses is read from a copy, which is decided once for a pool (its size and
//!   format): the copies then are as many textures as surfaces are out at once.
//! - **The newest frame** ([`NewestFrame`]) is the newest one the video thread can read, for the
//!   stuck check (`crate::health`): a capture whose frames all fail delivers nothing.
//! - **Size and colour.** A content that changes its size and a rebuild of the session
//!   (`bsp_capture::CaptureSession::rebuild`) that finds the display's colour mode changed bring
//!   surfaces of another size or format; those on the way keep theirs. Each frame carries its
//!   format with the display's levels to the video thread, whose passes tone-map an HDR frame to
//!   SDR.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bsp_capture::{CaptureBuffer, CapturedFrame};
use bsp_gpu::{CaptureTexture, GpuDevice, GpuError, Reads, surface_size};
use bsp_model::time::Timestamp;
use bsp_model::units::{CaptureFormat, FrameSize};

use crate::frame::handoff::HandOff;
use crate::stats::StageCounters;

/// Frames the capture hand-off holds (module doc, Depth).
pub(crate) const CAPTURE_DEPTH: usize = 4;
/// WGC's buffers (module doc, Buffers).
pub(crate) const CAPTURE_BUFFERS: u32 = 7;
/// [`CAPTURE_BUFFERS`] as a length.
const BUFFERS: usize = CAPTURE_BUFFERS as usize;

/// What a pass reads a captured frame through.
enum View {
    Surface(CaptureTexture),
    /// Module doc, A surface that may not be read.
    Copy(Arc<CaptureTexture>),
}

/// A captured frame on its way to the conversion. Its buffer goes back to WGC when this drops.
pub(crate) struct CaptureLease {
    /// Before the buffer, so it goes first (module doc, Given back when it was read).
    view: View,
    _buffer: CaptureBuffer,
}

impl CaptureLease {
    pub(crate) fn texture(&self) -> &CaptureTexture {
        match &self.view {
            View::Surface(texture) => texture,
            View::Copy(texture) => texture,
        }
    }

    /// The picture's size.
    pub(crate) fn size(&self) -> FrameSize {
        self.texture().size()
    }

    /// The card reads the surface even if no pass does: a copy of it is queued.
    fn is_copied(&self) -> bool {
        matches!(self.view, View::Copy(_))
    }
}

/// The frames the card still reads (module doc, Given back when it was read), on the video thread.
pub(crate) struct Held {
    device: Arc<GpuDevice>,
    reads: Reads<CaptureLease>,
}

impl Held {
    pub(crate) fn new(device: Arc<GpuDevice>) -> Result<Self, GpuError> {
        Ok(Self { reads: Reads::new(&device, BUFFERS)?, device })
    }

    /// The video thread is done with `lease`; a pass it queued reads it if `is_read`.
    pub(crate) fn done(&mut self, lease: CaptureLease, is_read: bool) {
        if is_read || lease.is_copied() {
            self.reads.hold(&self.device, lease);
        }
    }

    /// Gives back what the card has read; never waits.
    pub(crate) fn give_back(&mut self) {
        self.reads.give_back(&self.device);
    }

    /// Waits until the card has read everything and gives it back: the thread ends.
    pub(crate) fn finish(&mut self) {
        if let Err(error) = self.reads.finish(&self.device) {
            tracing::warn!("the capture's last frames go back unread: {error}");
        }
    }
}

/// A frame as the capture hands it on, and when it was captured.
pub(crate) type Arrival = (CaptureLease, Timestamp);
pub(crate) type CaptureHandOff = HandOff<Arrival, CAPTURE_DEPTH>;

/// When the newest frame the video thread can read was captured (module doc), written by the
/// callback and read by the health tick.
#[derive(Debug)]
pub(crate) struct NewestFrame(AtomicI64);

impl Default for NewestFrame {
    fn default() -> Self {
        Self(AtomicI64::new(i64::MIN))
    }
}

impl NewestFrame {
    fn set(&self, at: Timestamp) {
        self.0.store(at.as_hns(), Ordering::Relaxed);
    }

    /// `None` before the first.
    pub(crate) fn get(&self) -> Option<Timestamp> {
        let at = self.0.load(Ordering::Relaxed);
        (at != i64::MIN).then(|| Timestamp::from_hns(at))
    }
}

/// The state the WGC callback owns.
pub(crate) struct CaptureSink {
    device: Arc<GpuDevice>,
    out: Arc<CaptureHandOff>,
    newest: Arc<NewestFrame>,
    counters: Arc<StageCounters>,
    /// The surfaces no shader may read, by their size and format (module doc, A surface that may
    /// not be read), and the textures their copies go into.
    refused: Option<(FrameSize, CaptureFormat)>,
    copies: Vec<Arc<CaptureTexture>>,
    /// The first failure is logged; later ones are only counted.
    logged: bool,
}

impl CaptureSink {
    pub(crate) fn new(
        device: Arc<GpuDevice>,
        out: Arc<CaptureHandOff>,
        newest: Arc<NewestFrame>,
        counters: Arc<StageCounters>,
    ) -> Self {
        Self { device, out, newest, counters, refused: None, copies: Vec::new(), logged: false }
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
        self.newest.set(frame.time);
        let lease = CaptureLease { view, _buffer: frame.buffer };
        if let Some(evicted) = self.out.push((lease, frame.time)) {
            StageCounters::bump(&self.counters.dropped);
            drop(evicted);
        }
    }

    /// The view of the frame's surface, or of a copy of one no shader may read (module doc).
    fn view(&mut self, frame: &CapturedFrame) -> Result<View, GpuError> {
        let CapturedFrame { ref buffer, size, format, .. } = *frame;
        let pool = (surface_size(buffer.texture()), format);
        if self.refused != Some(pool) {
            match CaptureTexture::of_surface(&self.device, buffer.texture(), size, format) {
                Ok(view) => {
                    if self.refused.take().is_some() {
                        self.copies = Vec::new();
                    }
                    return Ok(View::Surface(view));
                }
                // Another format or size than the frame says: no copy reads that either.
                Err(error @ (GpuError::FormatMismatch { .. } | GpuError::SizeMismatch { .. })) => {
                    return Err(error);
                }
                Err(error) => {
                    self.copies = Vec::new();
                    let copy = self.copy(frame)?;
                    tracing::warn!("captured frames are read from a copy: {error}");
                    self.refused = Some(pool);
                    return Ok(copy);
                }
            }
        }
        self.copy(frame)
    }

    /// A copy of the frame's surface in a texture nobody uses.
    fn copy(&mut self, frame: &CapturedFrame) -> Result<View, GpuError> {
        let CapturedFrame { ref buffer, size, format, .. } = *frame;
        // One no lease holds, else a new one: at most as many as buffers are out.
        let free = self.copies.iter().position(|copy| Arc::strong_count(copy) == 1);
        let mut copy = match free.map(|at| self.copies.swap_remove(at)) {
            Some(copy) => copy,
            None => Arc::new(CaptureTexture::to_copy_into(&self.device, buffer.texture(), format)?),
        };
        if let Some(texture) = Arc::get_mut(&mut copy) {
            texture.copy_from(&self.device, buffer.texture(), size)?;
        }
        self.copies.push(Arc::clone(&copy));
        Ok(View::Copy(copy))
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

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
