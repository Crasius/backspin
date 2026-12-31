//! The encoder of the video thread (`frame::video`): converted frames into the hardware encoder
//! (`bsp_encode::Encoder`, the backend the session's GPU records through), packets into the ring
//! and a running recording's feed. Its log lines and health texts name the backend ("the encoder
//! (NVENC) failed 3 times within a minute").
//!
//! - **Open.** Lazily, at the first frame's size, with the session's codec, the backend the
//!   control thread's query named (`EncodeSupport::backend`) and the settings' rate and rate
//!   control (NV12, or AYUV for 4:4:4; an HDR capture arrives tone-mapped to SDR, and no
//!   HDR clip is built). The sequence header or the parameter sets
//!   become the session's `VideoSpec` through the route (`crate::ring`, Generations). `Encoder`
//!   is not `Send`, so it is created and dropped on the video thread.
//! - **The kept level**. An open that continues the stream the ring holds (the session
//!   published a video spec of the same codec, size and frame rate: a new thread after a
//!   device-loss rebuild, later a game's replay buffer coming back to the capture) names that
//!   header's level and tier (`bsp_encode::EncoderConfig::level`). Left to NVENC, the open would
//!   pick them from the bitrate in force, which a live change may have moved across a tier since
//!   the ring's first open, and the other header would begin a generation: the replay buffer would
//!   start over. Where the encoder refuses the open at that level
//!   (`bsp_encode::EncodeError::LevelRefused`, which NVENC answers for its initialize's invalid
//!   parameter without trying the session again without its QP delta map), a
//!   second session opens at the encoder's own choice, with one warning; the generation then
//!   begins, as before. Any other failure of the open is the open's error (Failure, Device
//!   loss).
//! - **Codec**. The control thread asks NVENC which codecs the session's GPU encodes
//!   before it starts the video thread ([`EncoderHealth::choose`]): the settings' codec where the
//!   GPU has it, else the next in the order AV1, HEVC, H.264, which health reports as
//!   `CodecFallback`. A codec the recorder's test found broken on this GPU with this driver
//!   (`bsp_model::control::codec_test`) counts as one the GPU lacks. A GPU whose answer names no
//!   codec keeps the settings' codec, and the open then fails as it would for any codec.
//! - **4:4:4**. The settings' 4:4:4 is a wish. The control thread decides it with the
//!   codec, before the stages start ([`EncoderHealth::choose_chroma`]): the session records
//!   4:4:4 only when its codec is one this GPU encodes in 4:4:4 and its decoder plays, as the
//!   session asked both (`crate::devices`, 4:4:4), and the device writes the AYUV picture.
//!   Otherwise it records 4:2:0, which health reports as `FullChromaOff` with the reason. The
//!   decision is the session's: the conversion and the encoder are built on it, and it
//!   changes only with a restart.
//! - **Reopen for a larger output** (`frame::pacing`, Output size). While no recording's feed is
//!   installed, the encoder takes a larger size the conversion asks for
//!   ([`OutputSize::accept`]). The first frame of another size ends the encoder's stream into
//!   the route (the end-of-stream flush) and opens a new one at that size with a keyframe; NVENC's
//!   largest frame goes back to the conversion. A reopen is no failure and takes nothing
//!   from the [`RestartBudget`].
//! - **A new rate control** ([`EncoderCommand::Rate`], `control::live`, Live changes). The running
//!   session takes another bitrate, another quality level or the switch between the two
//!   (`bsp_encode::Encoder::set_rate_control`): the stream goes on under the sequence header of
//!   its open, with a keyframe at the change only when the encoder needs one, and the ring keeps
//!   every packet. The session keeps the level and tier of its open, so NVENC refuses a
//!   bitrate above what they allow (`bsp_encode`'s NVENC setup, Level), and a session that cannot
//!   take a change answers `RateChangeNeedsReopen`. A refused change leaves the
//!   encoder as it was and is left for the control thread ([`EncoderHealth::refuse_rate`]),
//!   which restarts the pipeline on the new settings as for a change that is not live
//!   (`control::settings`, A change): a reopen here would begin a generation and end a running
//!   recording's file. The sequence header is read again after a change NVENC took; should it
//!   ever differ, a generation begins at a forced keyframe like a reopen's (`crate::ring`,
//!   Generations), so no file pairs the old header with the new frames. Without an encoder
//!   (before the first frame, after a failure) the next open takes the new rate control. A
//!   running recording keeps the feed it was started with, sized for the bitrate of its start
//!   (`config`, Recording feeds).
//! - **Sharper regions** ([`EncoderCommand::Regions`]). The settings' regions go into
//!   every open with the config, and a change of them into the running encoder's QP delta map
//!   between two frames (`bsp_encode::Encoder::set_regions`): no NVENC call, no keyframe, no new
//!   header, so the ring and a running recording never notice. An encoder that opened without a
//!   map (`bsp_encode::Encoder::takes_regions`) records evenly; while the settings mark regions,
//!   health says so as a note ([`EncoderHealth::regions_off`]).
//! - **Submit.** A fresh frame is registered once and submitted; a repeat submits the current
//!   frame again with the repeat's pts. `Busy` drains the oldest frame (waiting up to a period)
//!   and retries once; still busy, the frame is dropped and counted (PL-02, the oldest unencoded
//!   frame: every frame that waits behind it is newer).
//! - **Drain.** With each frame or repeat it gets, the packets that are done, without waiting; a
//!   captured frame no slot shows asks for none. AMD's encoder has no look that does not wait
//!   (`bsp_encode::CompletionMode::Timed`), so it is asked when it is full (Submit). When no next
//!   frame came for [`Encoding::overdue`], the thread waits for the packets itself, up to a period
//!   at a time ([`Encoding::take_owed`]). Each packet goes to the [`VideoRoute`].
//! - **Boundaries** (`crate::ring::order`). A recording's start and end, a cut and a new sequence
//!   header take effect behind the last frame the encoder took. While one waits
//!   ([`Encoding::owes`]), the thread takes the packets as they come, a wait of up to a period at
//!   a time ([`Encoding::take_owed`]), however many of these waits bring nothing: a frame is out
//!   once its packet is routed, or once the encoder that held it failed, which the cut is told.
//!   An encoder that gives nothing for [`STUCK`] while the thread waits for it has failed.
//! - **Keyframes.** NVENC's own GOP (1 s, closed) plus a forced keyframe whenever a recording
//!   starts, so it starts at once.
//! - **Failure.** A runtime error drops the encoder and its inputs; the next frame reopens it
//!   within the [`RestartBudget`] (3 a minute). An open that fails, or a spent budget, raises
//!   `EncoderFailed` through [`EncoderHealth`] until an open succeeds. Frames meanwhile are
//!   dropped and counted.
//! - **Device loss** (PL-09). A removed or reset device fails every call on it, and no reopen on
//!   it can succeed. Each video stage asks the device after a failure ([`DeviceLoss::lost`]):
//!   the conversion after a failed one and once a second (for the capture, whose
//!   callback has no error path), the encoder after a failed NVENC call. The first answer is
//!   kept for the session's control thread, which stops the stages and rebuilds them on a new
//!   device (`control::live`, Device loss). Until then the thread abandons its encoder without
//!   the end-of-stream flush, drops what arrives (counted) and keeps the recording's feed, which
//!   it hands back when it ends, so the recording goes on in the same file after the rebuild,
//!   whose encoder opens at the ring's level (The kept level).
//!   The device cannot be removed on purpose (`bsp_gpu::DeviceRemoval`), so tests inject the
//!   removal per stage through `seam`, which also counts the encoder opens for the
//!   end-to-end check of a live change.
//! - **Statistics.** `frames_encoded`, `encoder_queue_max` (frames in flight), and once a second
//!   the mean time from submit to packet (`encode_latency_us`).

mod health;
mod latency;
mod stream;

pub(crate) use health::{EncoderHealth, Fallback};

use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};

use bsp_encode::{
    CompletionMode, DrainWait, EncodeError, Encoder, EncoderConfig, InputId, KeyframeRequest,
    SubmitOutcome,
};
use bsp_gpu::{DeviceRemoval, GpuDevice};
use bsp_i18n::t;
use bsp_media::TrackSpec;
use bsp_model::settings::{RateControl, RecordingSettings, SharpRegions};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::{FrameRate, FrameSize};

use crate::clips::timeline::SessionSpecs;
use crate::clock::SharedClock;
use crate::config;
use crate::frame::convert::OutputLease;
use crate::frame::inputs::Inputs;
use crate::frame::pacing::{EncodeItem, OutputSize};
use crate::health::{MAX_RESTARTS, RestartBudget};
use crate::recording::feed::FeedProducer;
use crate::ring::order::Answer;
use crate::ring::{SharedRing, VideoRoute};
use crate::stats::StageCounters;
use latency::Latency;

/// How long the encoder may give nothing while the thread waits for a frame it holds (module
/// doc, Boundaries), our own number: longer than the 2 s after which Windows resets a GPU that
/// hangs (`TdrDelay`, [docs: learn.microsoft.com, "TDR registry keys"]), which is a device loss.
pub(crate) const STUCK: TimeSpan = TimeSpan::from_secs(3);

/// What the control thread tells the encoder. The first three take effect at their boundary
/// (module doc, Boundaries).
pub(crate) enum EncoderCommand {
    /// A recording starts: route packets into this feed from a forced keyframe on.
    StartFeed(FeedProducer),
    /// The recording ends with the last frame the encoder took.
    StopFeed,
    /// Answer once every frame the encoder took is in the ring, or lost.
    Cut(Answer),
    /// The run's game runs on another rate control (module doc, A new rate control).
    Rate(RateControl),
    /// The run's game runs on other sharper regions (module doc, Sharper regions).
    Regions(SharpRegions),
}

/// The stage that saw a device loss first (module doc, Device loss).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LossStage {
    /// The conversion's check once a second, which stands for the capture.
    Capture,
    Convert,
    Encode,
}

impl LossStage {
    fn label(self) -> &'static str {
        match self {
            Self::Capture => "the capture",
            Self::Convert => "the conversion",
            Self::Encode => "the encoder",
        }
    }
}

/// The loss of the video stages' device, kept from the first stage that saw it until the
/// control thread rebuilds the stages with a new one (module doc, Device loss).
#[derive(Debug, Default)]
pub(crate) struct DeviceLoss {
    removal: OnceLock<DeviceRemoval>,
}

impl DeviceLoss {
    /// Whether the device is lost. `query` asks the device (after a failed call, or at the
    /// periodic check); without it only a loss already seen, or the test seam's for `stage`,
    /// counts, so the per-frame call reads one atomic.
    pub(crate) fn lost(&self, device: &GpuDevice, stage: LossStage, query: bool) -> bool {
        if self.removal.get().is_some() {
            return true;
        }
        let removal = seam::take(stage).or_else(|| query.then(|| device.removal()).flatten());
        let Some(removal) = removal else { return false };
        if self.removal.set(removal).is_ok() {
            tracing::error!("{} found the GPU device lost: {removal}", stage.label());
        }
        true
    }

    /// The loss, once a stage saw it.
    pub(crate) fn removal(&self) -> Option<DeviceRemoval> {
        self.removal.get().copied()
    }

    /// A loss as a stage reports it, for a test without a device.
    #[cfg(test)]
    pub(crate) fn report(&self, removal: DeviceRemoval) {
        self.removal.get_or_init(|| removal);
    }
}

/// What the encoder is built from.
pub(crate) struct EncodeParts {
    pub(crate) device: Arc<GpuDevice>,
    /// The session's recording settings: the codec and 4:4:4 as the control thread decided them.
    pub(crate) recording: RecordingSettings,
    pub(crate) commands: Receiver<EncoderCommand>,
    pub(crate) clock: SharedClock,
    pub(crate) counters: Arc<StageCounters>,
    pub(crate) specs: Arc<SessionSpecs>,
    pub(crate) ring: Arc<SharedRing>,
    pub(crate) health: Arc<EncoderHealth>,
    pub(crate) loss: Arc<DeviceLoss>,
    /// The session's output size, shared with the conversion.
    pub(crate) size: Arc<OutputSize>,
}

/// The encoder half of the video thread (module doc).
pub(crate) struct Encoding {
    rate: FrameRate,
    period: TimeSpan,
    encoder: Option<Encoder>,
    inputs: Inputs,
    route: VideoRoute,
    force_key: bool,
    restarts: RestartBudget,
    last_error: Option<String>,
    latency: Latency,
    /// When the encoder took the newest frame.
    submitted: Timestamp,
    /// Since when the thread waits for an encoder that gives nothing ([`STUCK`]).
    silent: Option<Timestamp>,
    parts: EncodeParts,
}

impl Encoding {
    pub(crate) fn new(parts: EncodeParts) -> Self {
        let rate = config::frame_rate(&parts.recording);
        Self {
            rate,
            period: rate.frame_duration(),
            encoder: None,
            inputs: Inputs::default(),
            route: VideoRoute::new(Arc::clone(&parts.ring), Arc::clone(&parts.specs)),
            force_key: false,
            restarts: RestartBudget::default(),
            last_error: None,
            latency: Latency::default(),
            submitted: Timestamp::default(),
            silent: None,
            parts,
        }
    }

    /// Takes what the control thread asked for, in its order.
    pub(crate) fn commands(&mut self) {
        while let Ok(command) = self.parts.commands.try_recv() {
            match command {
                EncoderCommand::StartFeed(feed) => {
                    self.route.attach(feed);
                    self.force_key = true;
                }
                EncoderCommand::StopFeed => self.route.detach(),
                EncoderCommand::Cut(answer) => self.route.cut(answer),
                EncoderCommand::Rate(rate) => self.set_rate(rate),
                EncoderCommand::Regions(regions) => self.set_regions(regions),
            }
        }
    }

    /// The packets that are done, before the encoder gets its next frame (module doc, Drain).
    fn take_done(&mut self) {
        let Some(encoder) = self.encoder.as_ref() else { return };
        if encoder.in_flight() > 0 && encoder.completion_mode() != CompletionMode::Timed {
            let _taken = self.drain(DrainWait::Never);
        }
    }

    /// When the thread fetches the packets of the frames in flight itself, should no next frame
    /// come (module doc, Drain): one and a half periods after the newest, so a game that keeps its
    /// rate never has it look for one more reason. `None` while the encoder holds none.
    pub(crate) fn overdue(&self) -> Option<Timestamp> {
        let holds = self.encoder.as_ref().is_some_and(|encoder| encoder.in_flight() > 0);
        holds.then(|| self.submitted + TimeSpan::from_hns(self.period.as_hns() * 3 / 2))
    }

    /// A boundary waits at `now` for frames the encoder holds (module doc, Boundaries), or their
    /// packets are [`Self::overdue`].
    pub(crate) fn owes(&self, now: Timestamp) -> bool {
        self.route.waits() || self.overdue().is_some_and(|due| due <= now)
    }

    /// One wait for the packets that are owed (module doc, Drain and Boundaries).
    pub(crate) fn take_owed(&mut self) {
        let taken = self.drain(DrainWait::Oldest(self.period));
        self.release();
        let now = self.parts.clock.now();
        if taken > 0 || !self.owes(now) {
            self.silent = None;
            return;
        }
        let silent = now.since(*self.silent.get_or_insert(now));
        if silent >= STUCK {
            self.silent = None;
            let millis = u32::try_from(silent.as_millis()).unwrap_or(u32::MAX);
            self.fail(&EncodeError::Timeout { millis });
        }
    }

    /// The statistics of the time since the last call.
    pub(crate) fn publish(&mut self) {
        if let Some(us) = self.latency.take_mean_us() {
            StageCounters::set(&self.parts.counters.encode_latency_us, us);
        }
    }

    /// Takes another rate control into the running encoder (module doc, A new rate control).
    fn set_rate(&mut self, rate: RateControl) {
        self.parts.recording.rate_control = rate;
        let Some(encoder) = self.encoder.as_mut() else { return };
        match encoder.set_rate_control(rate) {
            Ok(change) => {
                tracing::info!("the encoder runs on {rate:?} now ({change:?})");
                seam::rate_taken();
                match stream::spec_of(encoder, self.rate) {
                    Ok(spec) => {
                        if self.route.reconfigured(spec) {
                            tracing::warn!(
                                "the new rate control changed the stream's sequence header; \
                                 the replay buffer starts over at the next keyframe"
                            );
                            self.force_key = true;
                        }
                    }
                    Err(detail) => tracing::warn!("after the new rate control: {detail}"),
                }
            }
            Err(error) => {
                if self.device_lost(true) {
                    return;
                }
                tracing::warn!(
                    "the encoder ({}) did not take {rate:?} in its session; the pipeline \
                     restarts with it: {error}",
                    self.parts.health.backend().label()
                );
                self.parts.health.refuse_rate();
            }
        }
    }

    /// Takes other sharper regions into the running encoder (module doc, Sharper regions).
    fn set_regions(&mut self, regions: SharpRegions) {
        self.parts.recording.sharp_regions = regions;
        if let Some(encoder) = self.encoder.as_mut() {
            encoder.set_regions(regions);
            tracing::info!("the encoder sharpens {} now", regions.summary());
        }
        self.note_regions();
    }

    /// Tells health whether the running encoder ignores the settings' regions.
    fn note_regions(&self) {
        let marked = !self.parts.recording.sharp_regions.is_empty();
        let ignoring = self.encoder.as_ref().filter(|encoder| marked && !encoder.takes_regions());
        self.parts.health.set_regions_off(ignoring.map(|encoder| encoder.config().codec));
    }

    /// Takes a larger size the conversion asks for, unless a recording runs or a boundary waits
    /// (module doc, Reopen for a larger output).
    pub(crate) fn follow_size(&mut self) {
        if self.route.is_bound() || self.parts.size.proposal().is_none() {
            return;
        }
        if let Some(size) = self.parts.size.accept() {
            tracing::info!("the output grows to {size}");
            self.route.expect_generation();
        }
    }

    /// Encodes `item`. What the encoder is done with returns to the pool with it, so the next
    /// conversion finds a texture: the encoder holds two at most and one is shown.
    pub(crate) fn encode(&mut self, item: EncodeItem<OutputLease>) {
        let is_slot = !matches!(item, EncodeItem::Ask { .. });
        if self.device_lost(false) {
            if is_slot {
                StageCounters::bump(&self.parts.counters.dropped);
            }
        } else {
            self.take_done();
            self.take(item);
            self.release();
        }
        if is_slot {
            seam::handled();
        }
    }

    /// Opens the encoder and shows it `target`, which holds no picture yet (`frame::inputs`, Spare
    /// rows).
    fn ask(&mut self, target: &OutputLease) {
        if self.ensure_open(target.size())
            && let Some(encoder) = self.encoder.as_mut()
            && let Err(error) = self.inputs.id(encoder, &self.parts.device, target)
        {
            self.fail(&error);
        }
    }

    fn take(&mut self, item: EncodeItem<OutputLease>) {
        match item {
            EncodeItem::Ask { target } => self.ask(&target),
            EncodeItem::Fresh { target, pts } => {
                if !self.ensure_open(target.size()) {
                    StageCounters::bump(&self.parts.counters.dropped);
                    return;
                }
                let Some(encoder) = self.encoder.as_mut() else { return };
                match self.inputs.id(encoder, &self.parts.device, &target) {
                    Ok(Some(id)) => {
                        self.inputs.show(target, id);
                        if self.submit(id, pts) {
                            self.parts.device.sent_by_reader();
                        }
                    }
                    // The next frame comes in a texture the encoder takes.
                    Ok(None) => StageCounters::bump(&self.parts.counters.dropped),
                    Err(error) => {
                        StageCounters::bump(&self.parts.counters.dropped);
                        self.fail(&error);
                    }
                }
            }
            EncodeItem::Repeat { pts } => {
                if let Some(id) = self.inputs.current() {
                    let _taken = self.submit(id, pts);
                }
            }
        }
    }

    /// Whether the encoder took it.
    fn submit(&mut self, id: InputId, pts: Timestamp) -> bool {
        let key = if self.force_key { KeyframeRequest::Force } else { KeyframeRequest::Auto };
        for attempt in 0..2 {
            let Some(encoder) = self.encoder.as_mut() else { break };
            #[cfg(test)]
            let stage = crate::stages::ENCODE_SUBMIT.time();
            let submitted = encoder.submit(id, pts, key);
            #[cfg(test)]
            drop(stage);
            match submitted {
                Ok(SubmitOutcome::Submitted) => {
                    self.force_key = false;
                    self.route.submitted();
                    self.submitted = self.parts.clock.now();
                    self.latency.submitted(self.submitted);
                    let in_flight = u32::try_from(encoder.in_flight()).unwrap_or(u32::MAX);
                    StageCounters::raise(&self.parts.counters.encoder_queue_max, in_flight);
                    return true;
                }
                Ok(SubmitOutcome::Busy) if attempt == 0 => {
                    let _taken = self.drain(DrainWait::Oldest(self.period));
                }
                Ok(SubmitOutcome::Busy) => StageCounters::bump(&self.parts.counters.dropped),
                Err(error) => {
                    StageCounters::bump(&self.parts.counters.dropped);
                    self.fail(&error);
                    break;
                }
            }
        }
        false
    }

    /// Routes the packets that are done, the oldest waited for as `wait` says; how many.
    fn drain(&mut self, wait: DrainWait) -> usize {
        let Some(encoder) = self.encoder.as_mut() else { return 0 };
        if seam::drain_refused() {
            return 0;
        }
        let (route, latency) = (&mut self.route, &mut self.latency);
        let (clock, counters) = (&self.parts.clock, &self.parts.counters);
        #[cfg(test)]
        let _stage = crate::stages::ENCODE_DRAIN.time();
        let drained = encoder.drain(wait, |packet| {
            seam::next_packet(packet.pts);
            #[cfg(test)]
            let stage = crate::stages::ENCODE_ROUTE.time();
            let recorded = route.packet(packet.pts, packet.keyframe, packet.data);
            #[cfg(test)]
            drop(stage);
            seam::routed(packet.pts, recorded);
            latency.drained(clock.now());
            StageCounters::bump(&counters.encoded);
        });
        drained.unwrap_or_else(|error| {
            self.fail(&error);
            0
        })
    }

    fn release(&mut self) {
        if let Some(encoder) = self.encoder.as_ref() {
            self.inputs.release(encoder);
        }
    }

    /// Opens the encoder for frames of `size` when none runs or the running one has another size
    /// (module doc, Open, Reopen for a larger output and Failure).
    fn ensure_open(&mut self, size: FrameSize) -> bool {
        if let Some(encoder) = self.encoder.as_ref() {
            let config = encoder.config();
            if FrameSize::new(config.width, config.height) == size {
                return true;
            }
            self.drain_out();
        } else if !self.restarts.take(self.parts.clock.now()) {
            let last = self.last_error.as_deref().unwrap_or_else(|| t!("video.no_detail"));
            let backend = self.parts.health.backend().label();
            let detail = t!("video.encoder", backend, tries = MAX_RESTARTS, last);
            self.parts.health.set(Some(detail));
            return false;
        }
        match self.open(size) {
            Ok((encoder, spec)) => {
                seam::encoder_opened();
                self.parts.size.set_max(encoder.max_size());
                self.route.opened(spec);
                self.encoder = Some(encoder);
                self.force_key = true;
                self.parts.health.set(None);
                self.note_regions();
                true
            }
            Err(_) if self.device_lost(true) => false,
            Err(detail) => {
                tracing::error!(
                    "the encoder ({}) did not open: {detail}",
                    self.parts.health.backend().label()
                );
                self.parts.health.set(Some(detail.clone()));
                self.last_error = Some(detail);
                false
            }
        }
    }

    /// A new encoder for frames of `size` and the video spec of its stream header (module doc,
    /// Open and The kept level).
    fn open(&self, size: FrameSize) -> Result<(Encoder, TrackSpec), String> {
        let backend = self.parts.health.backend();
        // 4:4:4 as the control thread decided.
        let config =
            EncoderConfig::from_settings(&self.parts.recording, backend, size.width, size.height);
        stream::open(&self.parts.device, config, &self.parts.specs, self.rate)
    }

    fn fail(&mut self, error: &EncodeError) {
        if self.device_lost(true) {
            return;
        }
        let backend = self.parts.health.backend().label();
        tracing::error!("the encoder ({backend}) failed; the next frame reopens it: {error:?}");
        self.last_error = Some(error.to_string());
        if let Some(encoder) = self.encoder.take()
            && matches!(error, EncodeError::Timeout { .. })
        {
            // Closing it in order would wait for the frames that do not come.
            encoder.abandon();
        }
        self.inputs.reset();
        self.route.lose();
    }

    /// Whether the device is lost (module doc, Device loss); the first time, the encoder is
    /// abandoned and its inputs returned.
    pub(crate) fn device_lost(&mut self, query: bool) -> bool {
        if !self.parts.loss.lost(&self.parts.device, LossStage::Encode, query) {
            return false;
        }
        if let Some(encoder) = self.encoder.take() {
            encoder.abandon();
            self.inputs.reset();
            self.route.lose();
        }
        true
    }

    /// Ends the encoder's stream: its last packets into the route, its inputs returned.
    fn drain_out(&mut self) {
        if let Some(encoder) = self.encoder.take() {
            let (route, counters) = (&mut self.route, &self.parts.counters);
            let finished = encoder.finish(|packet| {
                seam::next_packet(packet.pts);
                let recorded = route.packet(packet.pts, packet.keyframe, packet.data);
                seam::routed(packet.pts, recorded);
                StageCounters::bump(&counters.encoded);
            });
            if let Err(error) = finished {
                tracing::warn!("the encoder did not finish cleanly: {error:?}");
            }
        }
        self.inputs.reset();
        // What a clean end left out is lost.
        self.route.lose();
    }

    /// Drains the encoder into the route and hands back the recording's feed.
    pub(crate) fn finish(mut self) -> Option<FeedProducer> {
        self.drain_out();
        self.route.take_feed()
    }
}

/// The test seam of the video threads. A removal injected for one stage (module doc, Device
/// loss) is taken by the next check of that stage in this process, and every packet the threads
/// route is told, so an end-to-end test counts the frames that came through instead of the time
/// that passed. Process-wide, so the tests that use it run one at a time (`--test-threads=1`, as
/// every end-to-end test).
#[cfg(test)]
pub(crate) mod seam {
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicU64, Ordering};
    use std::sync::{Condvar, Mutex, PoisonError};

    use bsp_gpu::DeviceRemoval;
    use bsp_model::time::Timestamp;

    use super::LossStage;

    static INJECTED: AtomicU8 = AtomicU8::new(0);
    /// Rung after each change of the seam's state, for [`await_until`].
    static CHANGE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

    /// Wakes [`await_until`]; called after the change, under the lock the waiter checks under,
    /// so no change between its look and its wait is missed.
    fn changed() {
        let _held = CHANGE.0.lock().unwrap_or_else(PoisonError::into_inner);
        CHANGE.1.notify_all();
    }

    /// Blocks until `done` holds, woken by each change of the seam's state.
    pub(crate) fn await_until(mut done: impl FnMut() -> bool) {
        let held = CHANGE.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _held = CHANGE.1.wait_while(held, |()| !done()).unwrap_or_else(PoisonError::into_inner);
    }

    /// The packets routed so far, those of them that went into a recording's feed, and the pts of
    /// the last.
    static ROUTED: AtomicU64 = AtomicU64::new(0);
    static RECORDED: AtomicU64 = AtomicU64::new(0);
    static LAST_PTS: AtomicI64 = AtomicI64::new(0);

    pub(super) fn routed(pts: Timestamp, is_recorded: bool) {
        LAST_PTS.store(pts.as_hns(), Ordering::Release);
        RECORDED.fetch_add(u64::from(is_recorded), Ordering::AcqRel);
        ROUTED.fetch_add(1, Ordering::AcqRel);
        changed();
    }

    /// The pts of the last packet routed: the newest moment the ring and a recording hold.
    pub(crate) fn last_pts() -> Timestamp {
        Timestamp::from_hns(LAST_PTS.load(Ordering::Acquire))
    }

    /// Blocks until `count` more packets are routed; the pts of the last.
    pub(crate) fn await_packets(count: u64) -> Timestamp {
        let wanted = ROUTED.load(Ordering::Acquire) + count;
        await_until(|| ROUTED.load(Ordering::Acquire) >= wanted);
        last_pts()
    }

    /// Blocks until `count` more packets went into a recording's feed; the pts of the last packet.
    pub(crate) fn await_recorded(count: u64) -> Timestamp {
        let wanted = RECORDED.load(Ordering::Acquire) + count;
        await_until(|| RECORDED.load(Ordering::Acquire) >= wanted);
        last_pts()
    }

    /// Told the pts of each packet before it is routed ([`before_each_packet`]).
    type BeforePacket = Box<dyn FnMut(Timestamp) + Send>;
    static BEFORE_PACKET: Mutex<Option<BeforePacket>> = Mutex::new(None);

    /// Calls `before` with each packet's pts before it reaches the ring and the recording, on the
    /// video thread; `None` ends it.
    pub(crate) fn before_each_packet(before: Option<BeforePacket>) {
        *BEFORE_PACKET.lock().unwrap_or_else(PoisonError::into_inner) = before;
    }

    pub(super) fn next_packet(pts: Timestamp) {
        let mut before = BEFORE_PACKET.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(before) = before.as_mut() {
            before(pts);
        }
    }

    static REFUSED_DRAINS: AtomicU32 = AtomicU32::new(0);
    static DRAINS_REFUSED: AtomicU32 = AtomicU32::new(0);

    /// The next `drains` looks for finished packets find none, as when the wait for the oldest
    /// frame ends before the encoder finished it.
    pub(crate) fn refuse_drains(drains: u32) {
        REFUSED_DRAINS.store(drains, Ordering::Release);
    }

    /// Whether this look finds none ([`refuse_drains`]).
    pub(super) fn drain_refused() -> bool {
        let left =
            REFUSED_DRAINS.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
        if left.is_ok() {
            DRAINS_REFUSED.fetch_add(1, Ordering::AcqRel);
            changed();
        }
        left.is_ok()
    }

    /// The looks that found none so far ([`refuse_drains`]).
    pub(crate) fn drains_refused() -> u32 {
        DRAINS_REFUSED.load(Ordering::Acquire)
    }

    static SPARE_ROWS_REFUSED: AtomicBool = AtomicBool::new(false);

    /// Whether encoders refuse a texture with rows below the picture (`frame::inputs`, Spare rows).
    pub(crate) fn refuse_spare_rows(refuse: bool) {
        SPARE_ROWS_REFUSED.store(refuse, Ordering::Release);
    }

    pub(crate) fn spare_rows_refused() -> bool {
        SPARE_ROWS_REFUSED.load(Ordering::Acquire)
    }

    static HANDLED: AtomicU64 = AtomicU64::new(0);
    type AfterItem = Box<dyn FnMut() + Send>;
    static AFTER_ITEM: Mutex<Option<AfterItem>> = Mutex::new(None);

    /// Calls `after` on the video thread behind each item it handled; `None` ends it.
    pub(crate) fn after_each_item(after: Option<AfterItem>) {
        *AFTER_ITEM.lock().unwrap_or_else(PoisonError::into_inner) = after;
    }

    pub(super) fn handled() {
        HANDLED.fetch_add(1, Ordering::AcqRel);
        changed();
        if let Some(after) = AFTER_ITEM.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            after();
        }
    }

    /// The items the encoders of this process took from the conversion so far.
    pub(crate) fn items_handled() -> u64 {
        HANDLED.load(Ordering::Acquire)
    }

    fn code(stage: LossStage) -> u8 {
        match stage {
            LossStage::Capture => 1,
            LossStage::Convert => 2,
            LossStage::Encode => 3,
        }
    }

    /// The next check of `stage` reports a reset device.
    pub(crate) fn inject(stage: LossStage) {
        INJECTED.store(code(stage), Ordering::Release);
    }

    /// Whether an injected removal still waits for its stage.
    pub(crate) fn pending() -> bool {
        INJECTED.load(Ordering::Acquire) != 0
    }

    pub(crate) fn take(stage: LossStage) -> Option<DeviceRemoval> {
        let taken = INJECTED.compare_exchange(code(stage), 0, Ordering::AcqRel, Ordering::Acquire);
        if taken.is_ok() {
            changed();
        }
        taken.is_ok().then_some(DeviceRemoval::Reset)
    }

    static REFUSED: AtomicU32 = AtomicU32::new(0);

    /// The next `tries` rebuild tries fail as if no device opened (`control::live`).
    pub(crate) fn refuse_rebuilds(tries: u32) {
        REFUSED.store(tries, Ordering::Release);
    }

    /// Why this rebuild try fails, while refused tries are left.
    pub(crate) fn rebuild_refused() -> Option<String> {
        let left = REFUSED.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
        left.is_ok().then(|| "the test refused the device".to_owned())
    }

    static OPENS: AtomicU32 = AtomicU32::new(0);

    pub(super) fn encoder_opened() {
        OPENS.fetch_add(1, Ordering::Relaxed);
    }

    /// The encoders the video threads of this process opened so far.
    pub(crate) fn encoder_opens() -> u32 {
        OPENS.load(Ordering::Relaxed)
    }

    static RATES: AtomicU32 = AtomicU32::new(0);

    pub(super) fn rate_taken() {
        RATES.fetch_add(1, Ordering::Relaxed);
        changed();
    }

    /// The rate controls the running encoders of this process took in their sessions so far.
    pub(crate) fn rates_taken() -> u32 {
        RATES.load(Ordering::Relaxed)
    }

    static RULES: AtomicU32 = AtomicU32::new(0);

    /// A detector with new rules took the place of the one before (`crate::detect::renew`).
    pub(crate) fn rules_taken_over() {
        RULES.fetch_add(1, Ordering::Relaxed);
        changed();
    }

    /// How often new rules took over in this process so far.
    pub(crate) fn rules_taken() -> u32 {
        RULES.load(Ordering::Relaxed)
    }

    static CAPTURE_REBUILDS: AtomicU32 = AtomicU32::new(0);

    /// The control thread rebuilt the holder's capture session for its health (`control::ticks`).
    pub(crate) fn capture_rebuilt() {
        CAPTURE_REBUILDS.fetch_add(1, Ordering::Relaxed);
        changed();
    }

    /// The capture sessions the control threads of this process rebuilt for their health so far.
    pub(crate) fn capture_rebuilds() -> u32 {
        CAPTURE_REBUILDS.load(Ordering::Relaxed)
    }
}

/// A shipped build has no seam: nothing is ever injected or refused.
#[cfg(not(test))]
pub(crate) mod seam {
    use bsp_gpu::DeviceRemoval;
    use bsp_model::time::Timestamp;

    use super::LossStage;

    pub(super) fn take(_stage: LossStage) -> Option<DeviceRemoval> {
        None
    }

    pub(crate) fn rebuild_refused() -> Option<String> {
        None
    }

    pub(super) fn next_packet(_pts: Timestamp) {}

    pub(super) fn routed(_pts: Timestamp, _is_recorded: bool) {}

    pub(super) fn handled() {}

    pub(super) fn drain_refused() -> bool {
        false
    }

    pub(crate) const fn spare_rows_refused() -> bool {
        false
    }

    pub(super) fn encoder_opened() {}

    pub(super) fn rate_taken() {}

    pub(crate) fn rules_taken_over() {}

    pub(crate) fn capture_rebuilt() {}
}
