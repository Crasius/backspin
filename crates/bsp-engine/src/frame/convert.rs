//! The conversion thread (crate doc, Threads): capture leases through the pacer
//! (`frame::pacing`), each fresh slot converted on the GPU into a pooled NV12 texture (AYUV in a
//! 4:4:4 session), handed to the encoder thread. It waits for its input, until the pacer can close
//! its next slot without one (`FramePacer::next_close`) or the statistics are due, whichever comes
//! first: with frames coming, one wake a frame; in a stall, one a duplicate. A wait ends up to a
//! millisecond late (in the health check's stall at 60 fps, waits of 8.3 ms took 9.0 to 9.5 ms),
//! which delays a duplicate by as much and moves no stamp, so nothing here raises the system
//! timer's resolution or waits on a timer of its own.
//!
//! - **Output size** (`frame::pacing`, Output size). Each arrival's content size gives the target
//!   size; the first sets the output, a larger one that holds is proposed to the encoder thread,
//!   and once it takes it the output pool is recreated at that size on the next arrival. Every
//!   other content size is scaled into the current output, whose aspect ratio may then differ
//!   \[untested\].
//! - **Black capture** (`frame::content`): each arrival's capture texture goes to the check
//!   first, which reads the thumbnails that are done and, at most twice a second, submits this
//!   one. Its pass is a dispatch, and this is the thread that binds compute state.
//! - **Detector** (`crate::detect`): each arrival's capture texture goes to the session's
//!   detector, if it has one, before the lease moves into the pacer: the region pass at the
//!   detector rate, the poll and the tick, none of which waits.
//! - **Tone map** (`frame::tone`): before the check, each arrival reads the run's latch
//!   at its frame time and hands the one state to the converter, the check's thumbnails and the
//!   detector's region pass; a state that did not change rewrites no constant buffer.
//! - **Statistics.** Once a second the pacer's counters, the converter's mean GPU time and the
//!   detector's cost and losses go to the stage counters.
//! - **Device loss** (`frame::encode`, Device loss). A failed conversion asks the device, and so
//!   does the check once a second, which stands for the capture: its copies fail inside the WGC
//!   callback without reaching this thread. Once the device is lost, this thread drops what
//!   arrives (counted) until the control thread stops it for the rebuild.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bsp_gpu::{Converter, GpuDevice, GpuError, Lease, OutputFormat, OutputPool, OutputTexture};
use bsp_model::settings::OutputResolution;
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};

use crate::clock::SharedClock;
use crate::detect::{GpuRegions, LiveDetector};
use crate::frame::capture::{CaptureHandOff, CaptureLease};
use crate::frame::content::{ContentCheck, ContentWatch};
use crate::frame::encode::{DeviceLoss, LossStage};
use crate::frame::pacing::{Convert, EncodeHandOff, OutputSize, Pacing, SizeFollow, target_size};
use crate::frame::tone::ToneLatch;
use crate::stats::StageCounters;

/// Output textures: two in NVENC, two queued, one shown (repeats), one being written.
pub(crate) const OUTPUT_POOL: usize = 6;
const PUBLISH_EVERY: TimeSpan = TimeSpan::from_secs(1);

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
    /// A larger size is proposed to the encoder thread.
    proposing: bool,
    logged: bool,
}

impl GpuConvert {
    /// Sizes the output for content of `content` arriving at `at` (module doc, Output size):
    /// the pool at the current output size, a larger size proposed once it held.
    fn prepare(&mut self, content: FrameSize, at: Timestamp) -> Result<(), GpuError> {
        let target = target_size(content, self.resolution, self.size.max(), self.width_step)?;
        let current = self.size.start(target);
        let grow = self.follow.grow(target, current, at);
        if grow.is_some() || self.proposing {
            self.size.propose(grow);
            self.proposing = grow.is_some();
        }
        if let Some(pool) = self.pool.as_mut() {
            if pool.resize(&self.device, current)? {
                tracing::info!("the output pool is now {current}");
            }
        } else {
            self.pool = Some(OutputPool::new(&self.device, current, self.format, OUTPUT_POOL)?);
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
    type Source = CaptureLease;
    type Target = OutputLease;

    fn acquire(&mut self) -> Option<OutputLease> {
        self.pool.as_ref()?.acquire()
    }

    fn convert(&mut self, source: &CaptureLease, target: &OutputLease) -> bool {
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
}

/// What the conversion thread is built from.
pub(crate) struct ConvertParts {
    pub(crate) device: Arc<GpuDevice>,
    pub(crate) rate: FrameRate,
    pub(crate) resolution: OutputResolution,
    /// The step of the widths the session's encoder codes (`bsp_encode::width_step`).
    pub(crate) width_step: u32,
    /// What the conversion writes: NV12, or AYUV in a 4:4:4 session.
    pub(crate) format: OutputFormat,
    pub(crate) input: Arc<CaptureHandOff>,
    pub(crate) output: Arc<EncodeHandOff<OutputLease>>,
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) clock: SharedClock,
    pub(crate) counters: Arc<StageCounters>,
    pub(crate) loss: Arc<DeviceLoss>,
    /// The session's output size, shared with the encoder thread.
    pub(crate) size: Arc<OutputSize>,
    /// The black-capture check's run, read by the health tick.
    pub(crate) content: Arc<ContentWatch>,
    /// The run's tone latch (module doc, Tone map).
    pub(crate) tone: Arc<ToneLatch>,
}

/// The session's detector on the conversion thread.
pub(crate) type SessionDetector = LiveDetector<GpuRegions>;

/// Starts the conversion thread with the session's detector, if any; the converter and the
/// black-capture check are created first, here on the control thread, so a GPU without the shader
/// support fails here.
pub(crate) fn spawn(
    parts: ConvertParts,
    detector: Option<SessionDetector>,
) -> Result<JoinHandle<()>, String> {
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
        logged: false,
    };
    let pacing = Pacing::new(parts.rate, convert).ok_or("the frame rate is zero")?;
    let content =
        ContentCheck::new(&parts.device, Arc::clone(&parts.content), Arc::clone(&parts.tone));
    thread::Builder::new()
        .name("bsp-engine convert".to_owned())
        .spawn(move || run(&parts, pacing, content, detector))
        .map_err(|e| e.to_string())
}

fn run(
    parts: &ConvertParts,
    mut pacing: Pacing<GpuConvert>,
    mut content: ContentCheck,
    mut detector: Option<SessionDetector>,
) {
    parts.input.register_consumer();
    let mut published = parts.clock.now();
    loop {
        if parts.loss.removal().is_some() {
            drop_arrivals(parts);
            if parts.stop.load(Ordering::Acquire) {
                break;
            }
            // The next arrival or the stop wakes it.
            thread::park();
            continue;
        }
        while let Some((lease, at)) = parts.input.pop() {
            if let Err(error) = pacing.convert_mut().prepare(lease.size(), at) {
                pacing.convert_mut().log_once("the output pool", &error);
                StageCounters::bump(&parts.counters.dropped);
                continue;
            }
            let tone = parts.tone.state(at);
            pacing.convert_mut().converter.set_tone(tone);
            content.set_tone(tone);
            if let Some(detector) = detector.as_mut() {
                detector.set_tone(tone);
            }
            {
                #[cfg(test)]
                let _stage = crate::stages::CONVERT_CONTENT.time();
                content.on_frame(&parts.device, lease.texture(), at);
            }
            if let Some(detector) = detector.as_mut() {
                #[cfg(test)]
                let _stage = crate::stages::CONVERT_DETECTOR.time();
                detector.on_frame(lease.texture(), at);
            }
            #[cfg(test)]
            let _stage = crate::stages::CONVERT_ARRIVE.time();
            pacing.arrive(at, lease, &parts.output);
        }
        let now = parts.clock.now();
        #[cfg(test)]
        let tick = crate::stages::CONVERT_TICK.time();
        pacing.tick(now, &parts.output);
        #[cfg(test)]
        drop(tick);
        if now.since(published) >= PUBLISH_EVERY {
            published = now;
            publish(&mut pacing, detector.as_mut(), &parts.counters);
            // The capture's check (module doc, Device loss); the next round sees the answer.
            parts.loss.lost(&parts.device, LossStage::Capture, true);
        }
        if parts.stop.load(Ordering::Acquire) {
            break;
        }
        let statistics = published + PUBLISH_EVERY;
        let due = pacing.next_close().map_or(statistics, |close| close.min(statistics));
        thread::park_timeout(until(due, now));
    }
    if parts.loss.removal().is_none() {
        pacing.finish(&parts.output);
    }
    publish(&mut pacing, detector.as_mut(), &parts.counters);
}

/// Drops the arrivals of a lost device, counted (module doc, Device loss).
fn drop_arrivals(parts: &ConvertParts) {
    while let Some((lease, _)) = parts.input.pop() {
        drop(lease);
        StageCounters::bump(&parts.counters.dropped);
    }
}

fn publish(
    pacing: &mut Pacing<GpuConvert>,
    detector: Option<&mut SessionDetector>,
    counters: &StageCounters,
) {
    pacing.publish(counters);
    if let Some(us) = pacing.convert_mut().converter.take_mean_gpu_us() {
        StageCounters::set(&counters.convert_gpu_us, us);
    }
    if let Some(detector) = detector {
        detector.publish();
    }
}

/// The wait from `now` until `due`; none once it has passed.
fn until(due: Timestamp, now: Timestamp) -> Duration {
    let hns = u64::try_from(due.since(now).as_hns()).unwrap_or(0);
    Duration::from_nanos(hns.saturating_mul(100))
}
