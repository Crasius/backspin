//! The conversion of the video thread (`frame::video`): capture leases through the pacer
//! (`frame::pacing`), each fresh slot converted on the GPU into a pooled NV12 texture (AYUV in a
//! 4:4:4 session) and handed on to the encoder.
//!
//! - **Output size** (`frame::pacing`, Output size). Each arrival's content size gives the target
//!   size; the first sets the output, a larger one that holds is proposed to the encoder,
//!   and once it takes it the output pool is recreated at that size on the next arrival. Every
//!   other content size is scaled to fit the current output, with bars where its shape is another
//!   (`bsp_gpu`'s `size`, Another shape).
//! - **Black capture** (`frame::content`): each arrival's capture texture goes to the check
//!   first, which reads the thumbnails that are done and, at most twice a second, submits this
//!   one.
//! - **Detector** (`crate::detect`): each arrival's capture texture goes to the session's
//!   detector, if it has one, before the lease moves into the pacer: the region pass at the
//!   detector rate, the poll and the tick, none of which waits.
//! - **Tone map** (`frame::tone`): before the check, each arrival reads the run's latch
//!   at its frame time and hands the one state to the converter, the check's thumbnails and the
//!   detector's region pass; a state that did not change rewrites no constant buffer.
//! - **The surface** goes back to WGC once the card ran every pass over it (`frame::capture`, Given
//!   back when it was read): the check's, the detector's and the conversion's.
//! - **Statistics.** Once a second the pacer's counters, the converter's mean GPU time and the
//!   detector's cost and losses go to the stage counters.
//! - **Device loss** (`frame::encode`, Device loss). A failed conversion asks the device, and so
//!   does the check once a second, which stands for the capture: a lost device brings no more
//!   frames, so no call here would fail. Once the device is lost, the thread drops what arrives
//!   (counted) until the control thread stops it for the rebuild.

use std::sync::Arc;

use bsp_gpu::{Converter, GpuDevice, GpuError, Lease, OutputFormat, OutputPool, OutputTexture};
use bsp_model::settings::OutputResolution;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};

use crate::detect::{GpuRegions, LiveDetector};
use crate::frame::capture::{Arrival, CaptureHandOff, CaptureLease, Copies, Held, NewestFrame};
use crate::frame::content::{ContentCheck, ContentWatch};
use crate::frame::encode::{DeviceLoss, LossStage};
use crate::frame::pacing::{Convert, EncodeItem, OutputSize, Pacing, SizeFollow, target_size};
use crate::frame::tone::ToneLatch;
use crate::stats::StageCounters;

/// Output textures: two the encoder reads, one shown (repeats), one being written.
pub(crate) const OUTPUT_POOL: usize = 4;

pub(crate) type OutputLease = Lease<OutputTexture>;

/// The GPU side of the pacer's fresh slots.
pub(crate) struct GpuConvert {
    device: Arc<GpuDevice>,
    loss: Arc<DeviceLoss>,
    converter: Converter,
    format: OutputFormat,
    pool: Option<OutputPool>,
    resolution: OutputResolution,
    width_step: u32,
    size: Arc<OutputSize>,
    follow: SizeFollow,
    /// A larger size is proposed to the encoder.
    proposing: bool,
    held: Held,
    logged: bool,
}

impl GpuConvert {
    /// Sizes the output for content of `content` arriving at `at` (module doc, Output size):
    /// the pool at the current output size, a larger size proposed once it held. The first pool's
    /// texture goes to `out` before a picture goes into one, for the encoder to say whether it takes
    /// such (`frame::inputs`, Spare rows).
    fn prepare(
        &mut self,
        (content, at): (FrameSize, Timestamp),
        out: &mut impl FnMut(EncodeItem<OutputLease>),
    ) -> Result<(), GpuError> {
        let target = target_size(content, self.resolution, self.size.max(), self.width_step)?;
        let current = self.size.start(target);
        let grow = self.follow.grow(target, current, at);
        if grow.is_some() || self.proposing {
            self.size.propose(grow);
            self.proposing = grow.is_some();
        }
        let pool = if let Some(pool) = self.pool.take() {
            self.pool.insert(pool)
        } else {
            let pool = OutputPool::new(&self.device, current, self.format, OUTPUT_POOL)?;
            if let Some(target) = pool.acquire() {
                out(EncodeItem::Ask { target });
            }
            self.pool.insert(pool)
        };
        if pool.resize(&self.device, current)? {
            tracing::info!("the output pool is now {current}");
        }
        Ok(())
    }

    fn log_once(&mut self, what: &str, error: &GpuError) {
        if !self.logged {
            self.logged = true;
            tracing::warn!("{what} failed (later failures are only counted): {error}");
        }
    }
}

impl Convert for GpuConvert {
    /// The surface and whether a pass before the conversion reads it.
    type Source = (CaptureLease, bool);
    type Target = OutputLease;

    fn acquire(&mut self) -> Option<OutputLease> {
        self.pool.as_ref()?.acquire()
    }

    fn convert(&mut self, (source, _): &Self::Source, target: &OutputLease) -> bool {
        if self.loss.lost(&self.device, LossStage::Convert, false) {
            return false;
        }
        #[cfg(test)]
        let _stage = crate::stages::CONVERT_NV12.time();
        match self.converter.convert(&self.device, source.texture(), target.texture()) {
            Ok(()) => true,
            Err(_) if self.loss.lost(&self.device, LossStage::Convert, true) => false,
            Err(error) => {
                self.log_once("the conversion", &error);
                false
            }
        }
    }

    fn done(&mut self, (source, is_read): Self::Source, is_converted: bool) {
        self.held.done(source, is_read || is_converted);
    }
}

/// What the conversion is built from.
pub(crate) struct ConvertParts {
    pub(crate) device: Arc<GpuDevice>,
    pub(crate) rate: FrameRate,
    pub(crate) resolution: OutputResolution,
    /// The step of the widths the session's encoder codes (`bsp_encode::width_step`).
    pub(crate) width_step: u32,
    /// What the conversion writes: NV12, or AYUV in a 4:4:4 session.
    pub(crate) format: OutputFormat,
    pub(crate) input: Arc<CaptureHandOff>,
    /// The newest frame the passes can read (`frame::capture`).
    pub(crate) newest: Arc<NewestFrame>,
    pub(crate) counters: Arc<StageCounters>,
    pub(crate) loss: Arc<DeviceLoss>,
    /// The session's output size, shared with the encoder.
    pub(crate) size: Arc<OutputSize>,
    /// The black-capture check's run, read by the health tick.
    pub(crate) content: Arc<ContentWatch>,
    /// The run's tone latch (module doc, Tone map).
    pub(crate) tone: Arc<ToneLatch>,
}

/// The session's detector on the video thread.
pub(crate) type SessionDetector = LiveDetector<GpuRegions>;

/// The conversion half of the video thread (module doc).
pub(crate) struct Conversion {
    parts: ConvertParts,
    pacing: Pacing<GpuConvert>,
    copies: Copies,
    content: ContentCheck,
    detector: Option<SessionDetector>,
}

impl Conversion {
    /// The conversion with the session's detector, if any. Made on the control thread, so a GPU
    /// without the shader support fails there.
    pub(crate) fn new(
        parts: ConvertParts,
        detector: Option<SessionDetector>,
    ) -> Result<Self, String> {
        let converter = Converter::new(&parts.device, parts.format).map_err(|e| e.to_string())?;
        let convert = GpuConvert {
            device: Arc::clone(&parts.device),
            loss: Arc::clone(&parts.loss),
            converter,
            format: parts.format,
            pool: None,
            resolution: parts.resolution,
            width_step: parts.width_step,
            size: Arc::clone(&parts.size),
            follow: SizeFollow::default(),
            proposing: false,
            held: Held::new(Arc::clone(&parts.device)).map_err(|e| e.to_string())?,
            logged: false,
        };
        let pacing = Pacing::new(parts.rate, convert).ok_or("the frame rate is zero")?;
        let content =
            ContentCheck::new(&parts.device, Arc::clone(&parts.content), Arc::clone(&parts.tone));
        let copies = Copies::new(Arc::clone(&parts.device), Arc::clone(&parts.newest));
        Ok(Self { parts, pacing, copies, content, detector })
    }

    /// Makes the calling thread the one each arrival wakes.
    pub(crate) fn register(&self) {
        self.parts.input.register_consumer();
    }

    /// Gives back the surfaces the card has read; never waits.
    pub(crate) fn give_back(&mut self) {
        self.pacing.convert_mut().held.give_back();
    }

    /// The thread is about to sleep at `now`: the card gets what the surfaces that are out wait for
    /// ([`Held::ask`]). When to look after them again, `None` when there are none. One and a half periods, as
    /// for a packet (`frame::encode`, Drain): with frames coming the next one's look is in time.
    pub(crate) fn look_again(&mut self, now: Timestamp) -> Option<Timestamp> {
        let period = self.parts.rate.frame_duration();
        let are_out = self.pacing.convert_mut().held.ask();
        are_out.then(|| now + TimeSpan::from_hns(period.as_hns() * 3 / 2))
    }

    /// The last look at the card: every surface goes back, those it still reads once it has.
    pub(crate) fn end(mut self) {
        self.drop_arrivals();
        self.pacing.finish(&mut |_| {});
        self.pacing.convert_mut().held.finish();
    }

    /// The next arrival, if one waits.
    pub(crate) fn next_arrival(&self) -> Option<Arrival> {
        self.parts.input.pop()
    }

    /// Hands `arrival` to the checks and the pacer; what that closes goes to `out`.
    pub(crate) fn arrive(
        &mut self,
        arrival: Arrival,
        out: &mut impl FnMut(EncodeItem<OutputLease>),
    ) {
        let at = arrival.time();
        let prepared = self.pacing.convert_mut().prepare((arrival.size(), at), out);
        // Behind it: a frame no output takes is read by nothing.
        let lease = match prepared.and_then(|()| self.copies.lease(arrival)) {
            Ok(lease) => lease,
            Err(error) => {
                self.pacing.convert_mut().log_once("a frame's preparation", &error);
                StageCounters::bump(&self.parts.counters.dropped);
                return;
            }
        };
        let tone = self.parts.tone.state(at);
        self.pacing.convert_mut().converter.set_tone(tone);
        self.content.set_tone(tone);
        if let Some(detector) = self.detector.as_mut() {
            detector.set_tone(tone);
        }
        let mut is_read = {
            #[cfg(test)]
            let _stage = crate::stages::CONVERT_CONTENT.time();
            self.content.on_frame(&self.parts.device, lease.texture(), at)
        };
        if let Some(detector) = self.detector.as_mut() {
            #[cfg(test)]
            let _stage = crate::stages::CONVERT_DETECTOR.time();
            is_read |= detector.on_frame(lease.texture(), at);
        }
        #[cfg(test)]
        let _stage = crate::stages::CONVERT_ARRIVE.time();
        self.pacing.arrive(at, (lease, is_read), out);
    }

    /// Closes the slots whose time ran out by `now` without an arrival; their items go to `out`.
    pub(crate) fn tick(&mut self, now: Timestamp, out: &mut impl FnMut(EncodeItem<OutputLease>)) {
        #[cfg(test)]
        let _stage = crate::stages::CONVERT_TICK.time();
        self.pacing.tick(now, out);
    }

    /// When [`Self::tick`] has a slot to close (`FramePacer::next_close`).
    pub(crate) fn next_close(&self) -> Option<Timestamp> {
        self.pacing.next_close()
    }

    /// Closes the pending slot: the end of the session.
    pub(crate) fn finish(&mut self, out: &mut impl FnMut(EncodeItem<OutputLease>)) {
        self.pacing.finish(out);
    }

    /// Drops the arrivals of a lost device, counted (module doc, Device loss).
    pub(crate) fn drop_arrivals(&self) {
        while let Some(arrival) = self.parts.input.pop() {
            drop(arrival);
            StageCounters::bump(&self.parts.counters.dropped);
        }
    }

    /// The statistics of the time since the last call (module doc, Statistics) and the
    /// capture's check (module doc, Device loss).
    pub(crate) fn publish(&mut self) {
        self.pacing.publish(&self.parts.counters);
        if let Some(us) = self.pacing.convert_mut().converter.take_mean_gpu_us() {
            StageCounters::set(&self.parts.counters.convert_gpu_us, us);
        }
        if let Some(detector) = self.detector.as_mut() {
            detector.publish();
        }
        self.parts.loss.lost(&self.parts.device, LossStage::Capture, true);
    }
}
