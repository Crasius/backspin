//! A run's replay buffer and, while its run holds the capture, its stages (crate doc, Threads):
//! the ring and track specs of one run, with the device, encoder, conversion, capture and audio
//! that fill it, started, parked, resumed and stopped by the control thread.
//!
//! - **Start**, from the end of the data flow: the GPU device (the settings' `general.gpu`, else the
//!   high-performance adapter, as everywhere; a chosen GPU that does not open falls back), the
//!   ring in the storage the settings and the drive allow (`crate::ring::spill`) and the track
//!   specs, the encoder thread, the game's detector (`crate::detect`, its flag
//!   set from the settings) and the conversion thread, the capture (the game's window, or its
//!   monitor when the settings say so or the window cannot be captured), the audio tracks. A
//!   video step that fails stops what started and fails the start; an audio track that does not
//!   open is left out and reported; a detector that does not set up is left out and logged, and
//!   why stays in its watch for the integration status (`crate::detect`, Report). The codec and
//!   4:4:4 are decided here once for the run ([`resume::session_recording`]).
//! - **Park** ([`Live::park`]): the run lost the capture. The stages stop in the order of the data
//!   flow (the capture parks: it hands no frame on; the conversion, the encoder, which flushes
//!   into the ring), then the audio tracks, then the ring is parked (`bsp_ring`, Stretches: the
//!   next keyframe begins a stretch). The NVENC session and the audio captures are released; the
//!   WGC session and the device it runs on are kept ([`capture`], Why kept: every session that
//!   starts and stops grows the process's GPU memory), and so are the ring, its spill thread and
//!   file, the specs, the output size, the codec and chroma and the detector's switch. A parked
//!   buffer is not written, so it holds what it held. Parking clears a device rebuild, the
//!   encoder's issue and a rate control the encoder refused: a loss seen just before the park
//!   starts no stage of a parked buffer, and the resume opens a new encoder at the kept level
//!   anyway. Its detector reports nothing until it runs again.
//! - **Resume** ([`Live::want_resume`], then [`Live::follow_device`]): the run holds the capture
//!   again. The reverse order: the audio tracks first (they need no device; a stretch's first
//!   keyframe is the capture's first arrival, and audio opened after it would leave the
//!   stretch's start silent), then the video stages on the kept capture's device (a new device
//!   for the run's adapter and a new session when the kept one cannot serve the resume:
//!   [`capture`], When a new session starts), the kept session handed the new conversion's sink,
//!   on the run's codec and chroma, never asked again (a settings change that alters them
//!   restarts the run's buffer, `control::settings`), with the rate, size and the rest from the
//!   settings in force. The encoder opens at the ring's level (`frame::encode`, The kept level),
//!   so its first keyframe continues the ring's stream: no generation, and the ring keeps every
//!   older stretch the buffer length still holds. A resume is the device rebuild's video half
//!   without a new device and capture session, plus an audio stop and start; the audio
//!   publishes its specs again, which replace the kept ones (`clips::timeline`, One audio spec
//!   per kind). An audio track that does not reopen is logged, not reported: the user only
//!   switched games.
//! - **A failed resume** (no device, NVENC refused the open, WGC refused a window that is still
//!   changing) leaves the buffer parked with its ring and specs, stops whatever started and
//!   parks the capture again, raises `EncoderFailed` with the try, and tries again on the
//!   device rebuild's schedule (`health::device_rebuild`: at once, then doubling waits,
//!   `health::REBUILD_TRIES` tries).
//!   After the last try the issue stays until the run takes the capture again or the user turns
//!   the replay buffer off and on. It never stops the run's buffer: that would empty it.
//! - **A recording waits** for the resume. A retarget of a recording holder parks its stages and
//!   splits the recording around the resume (`control::session`, New target); the new file's
//!   feeds start while the buffer is still parked when the resume's first try failed (WGC on a
//!   window that is still changing, the moment a game recreates its window). Both feeds wait
//!   here ([`feeds::takes_recording`]) and go to the stages that run again at the successful
//!   resume, as the device rebuild keeps the video feed (Device loss). When the resume's tries
//!   are spent, the waiting video feed is cut with its own reason, the capture of the game did
//!   not come back (`recording::feed::Cut::CaptureLost`; no GPU was lost), and the writer
//!   finishes the file it has.
//! - **Stop** ([`Live::stop`]), from the start of the data flow: the capture (its session ends),
//!   the conversion thread (it flushes the pacer), the encoder thread (it drains NVENC into the
//!   ring and a recording's feed), the audio (the captures end, the encoder thread flushes), the
//!   ring and in SSD mode its spill thread, whose file is deleted (`crate::ring::spill`). A
//!   recording's writer then sees both feeds end and finishes its file. A parked buffer stops the
//!   same way, with nothing left running but its spill thread and its parked capture session.
//! - **Device loss** (PL-09, `frame::encode`, Device loss). The control thread looks at every
//!   wake ([`Live::follow_device`]). Once a stage saw the device lost, the video stages stop
//!   (the encoder thread hands back a recording's feed, kept here meanwhile; the capture session
//!   ends with its device) and are rebuilt on a new device and capture session for the same
//!   adapter (its LUID, else the high-performance one, as at the start),
//!   with the same ring, specs, audio and detector settings, at the times
//!   `health::device_rebuild` decides: at once, then with doubling waits, at most
//!   `health::REBUILD_TRIES` tries. The ring keeps every packet; the new encoder starts with a
//!   keyframe, so a clip or the recording over the gap shows the last frame before it until the
//!   first after it (the MP4 writers take a sample's duration from the next pts). `EncoderFailed`
//!   names the loss and the try while the rebuild runs, and the spent budget after the last
//!   try, when a waiting recording ends; the rebuilt encoder's open clears it. A rebuild asks
//!   for the codec again: the encoder's health may name a fallback after a failure.
//! - **Live changes** ([`changes`]). New settings of the run's game that the buffer can take: the
//!   encoder's rate control, the ring's byte budget and span, the capture's cursor. A parked
//!   buffer takes the ring's and the cursor (on its kept session) at once and the rest at its
//!   resume, which opens on the settings in force.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread::JoinHandle;

use bsp_capture::{CaptureSession, CapturedFrame, GameSighting, TargetVisibility};
use bsp_gpu::{AdapterChoice, DeviceRemoval, GpuDevice, OutputFormat};
use bsp_i18n::t;
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::game::GameProfile;
use bsp_model::settings::{RecordingSettings, Settings};
use bsp_model::time::{Clock, TimeSpan, Timestamp};
use bsp_model::units::ByteSize;
use bsp_store::AppPaths;

use crate::audio::{AudioStart, AudioTracks};
use crate::clips::timeline::SessionSpecs;
use crate::clock::SharedClock;
use crate::config;
use crate::control::ControlMessage;
use crate::detect::{self, DetectorWatch, GpuRegions, Hud, Wiring};
use crate::frame::capture::{CaptureHandOff, CaptureSink};
use crate::frame::convert::{self, ConvertParts, OutputLease, SessionDetector};
use crate::frame::encode::{self, DeviceLoss, EncodeParts, EncoderCommand, EncoderHealth};
use crate::frame::pacing::{EncodeHandOff, OutputSize};
use crate::frame::{content::ContentWatch, tone::ToneLatch};
use crate::health::{self, CaptureHealth, REBUILD_TRIES, RebuildStep};
use crate::recording::feed::{Cut, FeedProducer};
use crate::ring::SharedRing;
use crate::ring::spill::{self, SpillThread};
use crate::stats::{OuterStats, StageCounters};

mod capture;
pub(super) mod changes;
pub(crate) mod feeds;
#[cfg(test)]
pub(crate) mod probe;
mod resume;

/// Commands the encoder thread may have waiting: a recording's start and stop, twice, and as
/// many rate controls; the thread empties the channel before every frame.
const ENCODER_COMMANDS: usize = 8;

/// What a session starts from.
#[derive(Clone, Copy)]
pub(crate) struct LiveStart<'a> {
    pub(crate) settings: &'a Settings,
    pub(crate) sighting: &'a GameSighting,
    /// The game as the catalog lists it, for its event sources.
    pub(crate) game: Option<&'a GameProfile>,
    /// The HUD profile its screen rules load (`super::scope::Scope::integration`).
    pub(crate) hud: Option<Hud<'a>>,
    pub(crate) clock: &'a SharedClock,
    pub(crate) counters: &'a Arc<StageCounters>,
    /// What the codec test found on each GPU (`crate::devices`).
    pub(crate) devices: &'a crate::devices::Devices,
    /// The control channel, for the detector's events.
    pub(crate) events: &'a SyncSender<ControlMessage>,
    /// The data folders, for the replay buffer's file in SSD mode (`crate::ring::spill`).
    pub(crate) paths: &'a AppPaths,
    /// SSD mode's block size (`super::scope::Scope::ssd_block`).
    pub(crate) ssd_block: ByteSize,
}

/// A thread with its own stop flag, ending with a `T`.
struct Stage<T = ()> {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<T>,
}

impl<T> Stage<T> {
    fn end(self, name: &str) -> Option<T> {
        self.stop.store(true, Ordering::Release);
        self.thread.thread().unpark();
        let ended = self.thread.join();
        if ended.is_err() {
            tracing::error!("the {name} thread panicked");
        }
        ended.ok()
    }
}

/// A device loss and its rebuild's progress (module doc, Device loss).
#[derive(Clone, Copy, Debug)]
struct Rebuild {
    removal: DeviceRemoval,
    lost_at: Timestamp,
    /// Tries that failed.
    tries: u32,
    /// The tries are spent; the issue stays until the session restarts.
    given_up: bool,
}

/// A resume the buffer waits for and its tries (module doc, A failed resume).
#[derive(Clone, Copy, Debug)]
struct Resume {
    /// When the run took the capture.
    since: Timestamp,
    /// Tries that failed.
    tries: u32,
    /// The tries are spent; the issue stays until the run takes the capture again.
    given_up: bool,
}

/// A run's replay buffer and its stages (module doc).
pub(crate) struct Live {
    luid: u64,
    /// When the video stages started, the capture's first frame due (a rebuild starts them again).
    started: Timestamp,
    /// When the stages last began (the start or a resume, not a rebuild): the newest stretch
    /// begins at the first keyframe after it (`bsp_ring`, Stretches).
    began: Timestamp,
    /// Since when the stages are parked (module doc, Park); `None` while they run.
    parked: Option<Timestamp>,
    /// The resume the parked buffer waits for (module doc, Resume).
    resume: Option<Resume>,
    /// The run's codec and 4:4:4, decided at the start and kept for every resume (module doc,
    /// Start, Resume).
    chosen: Option<(VideoCodec, bool)>,
    /// A test's buffer without threads ([`Live::without_threads`]): a resume opens no stage, and
    /// a recording's feeds stay here.
    #[cfg(test)]
    threadless: Option<feeds::Took>,
    /// The resume tries a test's buffer without threads still refuses
    /// ([`Live::refuse_resumes`]).
    #[cfg(test)]
    refused_resumes: u32,
    /// The fake capture of a test's buffer without threads ([`Live::fake_capture`]), parked,
    /// resumed and stopped where the real one is.
    #[cfg(test)]
    fake_capture: Option<capture::fake::Slot>,
    ring: Arc<SharedRing>,
    /// The ring's spill thread in SSD mode (`crate::ring::spill`).
    spill: Option<SpillThread>,
    /// A smaller byte budget the ring takes later ([`changes`], Ring).
    shrink: Option<changes::Shrink>,
    /// The span of a match the ring holds instead of the user's buffer length ([`changes`],
    /// The hold); `None` while it runs on the user's plan.
    held: Option<TimeSpan>,
    /// When the encoder's rate control last changed in this session ([`changes`], Sidecars).
    rate_changed: Option<Timestamp>,
    specs: Arc<SessionSpecs>,
    encoder_health: Arc<EncoderHealth>,
    /// The loss of the running video stages' device; a new one with every start of them.
    loss: Arc<DeviceLoss>,
    /// The output size, kept across a rebuild (`frame::pacing`, Output size).
    output: Arc<OutputSize>,
    rebuild: Option<Rebuild>,
    /// A recording's feed while no encoder thread runs (module doc, Device loss, A recording
    /// waits).
    feed: Option<FeedProducer>,
    /// A recording's audio feed while a parked buffer waits for its resume (module doc, A
    /// recording waits).
    audio_feed: Option<FeedProducer>,
    /// The detector's switch (`crate::detect`, When); unused by a game without a detector.
    detector_on: Arc<AtomicBool>,
    /// The detector's report or why it did not set up; `None` for a game without one, or one
    /// whose profile did not load (`control::integrations` knows that one).
    detector_watch: Option<DetectorWatch>,
    /// The black-capture check's run, written by the conversion thread (`crate::frame::content`).
    content: Arc<ContentWatch>,
    /// The run's HDR tone latch, kept by rebuilds, parks and resumes (`crate::frame::tone`).
    tone: Arc<ToneLatch>,
    /// The capture session and its device, running or kept while parked ([`capture`]).
    capture: Option<capture::Capture>,
    convert: Option<Stage>,
    encode: Option<(Stage<Option<FeedProducer>>, SyncSender<EncoderCommand>)>,
    audio: Option<AudioTracks>,
}

impl Live {
    /// Starts the pipeline for `start.sighting`; the audio tracks that did not open come back
    /// with their error. `hold` is the length of a match its ring should hold (`crate::config`,
    /// The hold).
    pub(crate) fn start(
        start: LiveStart<'_>,
        hold: Option<TimeSpan>,
    ) -> Result<(Self, Vec<(AudioTrackKind, String)>), String> {
        let gpu = AdapterChoice::of_setting(start.settings.general.gpu.as_ref());
        let device = Arc::new(open_device(gpu)?);
        let (recording, audio) = (&start.settings.recording, &start.settings.audio);
        let owner = config::ring_plan(recording, audio, None);
        let longer = hold.map(|hold| config::ring_plan(recording, audio, Some(hold)));
        let plans = (owner, longer.filter(|longer| longer.span > owner.span));
        let (ring, spill, plan) = spill::session_ring_holding(
            recording,
            plans,
            start.paths,
            start.clock,
            start.ssd_block,
        );
        let now = start.clock.now();
        let mut live = Self {
            luid: device.luid(),
            started: now,
            began: now,
            parked: None,
            resume: None,
            chosen: None,
            #[cfg(test)]
            threadless: None,
            #[cfg(test)]
            refused_resumes: 0,
            #[cfg(test)]
            fake_capture: None,
            ring: Arc::new(SharedRing::of(ring)),
            spill,
            shrink: None,
            held: (plan.span > owner.span).then_some(plan.span),
            rate_changed: None,
            specs: Arc::new(SessionSpecs::default()),
            encoder_health: Arc::new(EncoderHealth::default()),
            loss: Arc::new(DeviceLoss::default()),
            output: Arc::new(OutputSize::default()),
            rebuild: None,
            feed: None,
            audio_feed: None,
            detector_on: Arc::new(AtomicBool::new(false)),
            detector_watch: None,
            content: Arc::new(ContentWatch::default()),
            tone: Arc::new(ToneLatch::default()),
            capture: None,
            convert: None,
            encode: None,
            audio: None,
        };
        let recording = resume::session_recording(&mut live, &device, start);
        if let Err(error) = live.start_video(&device, start, recording) {
            live.stop(start.counters);
            return Err(error);
        }
        let failed = live.start_audio(start);
        Ok((live, failed))
    }

    /// Starts the audio tracks of `start`'s game; the ones that did not open come back with
    /// their error.
    fn start_audio(&mut self, start: LiveStart<'_>) -> Vec<(AudioTrackKind, String)> {
        let (audio, failed) = AudioTracks::start(AudioStart {
            sources: config::audio_sources(&start.settings.audio, start.sighting.pid),
            bitrate: start.settings.audio.bitrate,
            clock: start.clock.clone(),
            ring: Arc::clone(&self.ring),
            specs: Arc::clone(&self.specs),
            counters: Arc::clone(start.counters),
        });
        self.audio = Some(audio);
        failed
    }

    fn start_video(
        &mut self,
        device: &Arc<GpuDevice>,
        start: LiveStart<'_>,
        recording: RecordingSettings,
    ) -> Result<(), String> {
        self.started = start.clock.now();
        self.loss = Arc::new(DeviceLoss::default());
        let to_encoder = Arc::new(EncodeHandOff::<OutputLease>::new());
        let (commands, receiver) = mpsc::sync_channel(ENCODER_COMMANDS);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = encode::spawn(EncodeParts {
            device: Arc::clone(device),
            recording,
            input: Arc::clone(&to_encoder),
            commands: receiver,
            stop: Arc::clone(&stop),
            clock: start.clock.clone(),
            counters: Arc::clone(start.counters),
            specs: Arc::clone(&self.specs),
            ring: Arc::clone(&self.ring),
            health: Arc::clone(&self.encoder_health),
            loss: Arc::clone(&self.loss),
            size: Arc::clone(&self.output),
        })?;
        self.encode = Some((Stage { stop, thread }, commands));
        let to_convert = Arc::new(CaptureHandOff::new());
        let rate = config::frame_rate(&recording);
        let stop = Arc::new(AtomicBool::new(false));
        let parts = ConvertParts {
            device: Arc::clone(device),
            rate,
            resolution: recording.resolution,
            width_step: bsp_encode::width_step(self.encoder_health.backend(), recording.codec),
            format: if recording.full_chroma { OutputFormat::Ayuv } else { OutputFormat::Nv12 },
            input: Arc::clone(&to_convert),
            output: to_encoder,
            stop: Arc::clone(&stop),
            clock: start.clock.clone(),
            counters: Arc::clone(start.counters),
            loss: Arc::clone(&self.loss),
            size: Arc::clone(&self.output),
            content: Arc::clone(&self.content),
            tone: Arc::clone(&self.tone),
        };
        let thread = convert::spawn(parts, self.detector(device, start))?;
        self.convert = Some(Stage { stop, thread });
        let wanted = wanted(start, &recording);
        let sink = || {
            let mut sink = CaptureSink::new(
                Arc::clone(device),
                Arc::clone(&to_convert),
                Arc::clone(start.counters),
            );
            move |frame: &CapturedFrame<'_>| sink.on_frame(frame)
        };
        let begin = |target, sink| {
            CaptureSession::start(device.device(), target, &wanted.options, sink)
                .inspect(|_| capture::started())
                .map_err(|e| e.to_string())
        };
        capture::take(&mut self.capture, Arc::clone(device), &wanted, sink, begin)
            .map_err(|e| t!("video.capture", error = e))
    }

    /// Stops the capture, conversion and encoder threads, in the order of the data flow; the
    /// recording's feed the encoder thread held comes back.
    fn stop_video(&mut self) -> Option<FeedProducer> {
        if let Some(capture) = self.capture.take() {
            capture.stop();
        }
        #[cfg(test)]
        if let Some(fake) = self.fake_capture.as_mut() {
            fake.stop();
        }
        self.end_stages()
    }

    /// [`Live::stop_video`] with the capture parked, not stopped (module doc, Park).
    fn park_video(&mut self) -> Option<FeedProducer> {
        if let Some(capture) = self.capture.as_mut() {
            capture.park();
        }
        #[cfg(test)]
        if let Some(fake) = self.fake_capture.as_mut() {
            fake.park();
        }
        self.end_stages()
    }

    /// Ends the conversion and encoder threads; the recording's feed the encoder thread held
    /// comes back.
    fn end_stages(&mut self) -> Option<FeedProducer> {
        if let Some(stage) = self.convert.take() {
            stage.end("conversion");
        }
        #[cfg(test)]
        if let Some(took) = self.threadless.as_mut() {
            return took.video.take();
        }
        let (stage, _commands) = self.encode.take()?;
        stage.end("encoder").flatten()
    }

    /// Parks the stages at `now` (module doc, Park); a parked buffer stays as it is.
    pub(crate) fn park(&mut self, counters: &StageCounters, now: Timestamp) {
        if self.parked.is_some() {
            return;
        }
        // A recording pins its run to the capture, so none runs here; a feed left over ends.
        drop(self.park_video());
        self.feed = None;
        self.audio_feed = None;
        if let Some(audio) = self.audio.take() {
            audio.stop(counters);
        }
        #[cfg(test)]
        if let Some(took) = self.threadless.as_mut() {
            took.audio = None;
        }
        self.ring.park();
        self.rebuild = None;
        self.resume = None;
        self.encoder_health.set(None);
        // The resume opens a new encoder at the kept level: a refusal of the old one is spent.
        let _spent = self.encoder_health.take_rate_refused();
        self.parked = Some(now);
    }

    /// The run took the capture at `now`: a parked buffer resumes on the next
    /// [`Live::follow_device`], at once (module doc, Resume). A new hold of the capture starts the
    /// tries anew.
    pub(crate) fn want_resume(&mut self, now: Timestamp) {
        if self.parked.is_some() {
            self.resume = Some(Resume { since: now, tries: 0, given_up: false });
        }
    }

    /// The span of a match the ring holds instead of the user's buffer length ([`changes`],
    /// The hold).
    pub(crate) fn held(&self) -> Option<TimeSpan> {
        self.held
    }

    /// Since when the stages are parked; `None` while they run.
    pub(crate) fn parked_since(&self) -> Option<Timestamp> {
        self.parked
    }

    /// When the stages last began (module doc, Resume): the run's newest stretch begins at the
    /// first keyframe after it.
    pub(crate) fn began(&self) -> Timestamp {
        self.began
    }

    /// Follows a loss of the session's device (module doc, Device loss), or the resume a parked
    /// buffer waits for (module doc, Resume); the adapter's LUID once the video stages run again.
    pub(crate) fn follow_device(&mut self, start: LiveStart<'_>) -> Option<u64> {
        if self.parked.is_some() {
            return resume::follow(self, start);
        }
        let now = start.clock.now();
        if self.rebuild.is_none() {
            let removal = self.loss.removal()?;
            if let Some(feed) = self.stop_video() {
                self.feed = Some(feed);
            }
            self.rebuild = Some(Rebuild { removal, lost_at: now, tries: 0, given_up: false });
        }
        let rebuild = self.rebuild?;
        let Rebuild { removal, lost_at, tries, given_up } = rebuild;
        let lost = removal.to_string();
        match health::device_rebuild(lost_at, tries, now) {
            RebuildStep::Wait => None,
            RebuildStep::GiveUp if given_up => None,
            RebuildStep::GiveUp => {
                tracing::error!(
                    "{removal}; the capture and the encoder did not come back after \
                     {REBUILD_TRIES} tries"
                );
                let issue = t!("video.given_up", removal = lost, tries = REBUILD_TRIES);
                self.encoder_health.set(Some(issue));
                self.rebuild = Some(Rebuild { given_up: true, ..rebuild });
                // A waiting recording ends here; its writer finishes the file it has.
                if let Some(feed) = self.feed.take() {
                    feed.cut(Cut::DeviceLost);
                }
                None
            }
            RebuildStep::Try => {
                let tries = tries + 1;
                self.rebuild = Some(Rebuild { tries, ..rebuild });
                let issue = t!("video.rebuilding", removal = lost, tries, most = REBUILD_TRIES);
                self.encoder_health.set(Some(issue));
                self.rebuild_video(start)
            }
        }
    }

    /// One rebuild try (module doc, Device loss): the device, then the video stages; the feed
    /// that waited goes to the new encoder thread.
    fn rebuild_video(&mut self, start: LiveStart<'_>) -> Option<u64> {
        let rebuilt = encode::seam::rebuild_refused()
            .map_or_else(|| open_device(AdapterChoice::Luid(self.luid)).map(Arc::new), Err);
        let rebuilt = rebuilt.and_then(|device| {
            // The encoder's health may name a fallback codec now (module doc, Device loss).
            let recording = resume::session_recording(self, &device, start);
            self.start_video(&device, start, recording)?;
            Ok(device.luid())
        });
        match rebuilt {
            Ok(luid) => {
                tracing::info!("the video stages run again on a new device");
                self.luid = luid;
                self.rebuild = None;
                self.encoder_health.set(None);
                if let Some(feed) = self.feed.take() {
                    feeds::send(self, feed);
                }
                Some(luid)
            }
            Err(error) => {
                tracing::warn!("the device rebuild failed: {error}");
                if let Some(feed) = self.stop_video() {
                    self.feed = Some(feed);
                }
                None
            }
        }
    }

    /// The game's detector with its flag set from the settings and its watch kept; `None` for a
    /// game without one.
    fn detector(
        &mut self,
        device: &Arc<GpuDevice>,
        start: LiveStart<'_>,
    ) -> Option<SessionDetector> {
        let game = start.game?;
        let integration = start.hud.map(|hud| hud.game);
        self.set_detector(detect::runs_for(game, integration, start.settings));
        let wiring = Wiring {
            game: start.sighting.game.clone(),
            on: Arc::clone(&self.detector_on),
            events: start.events.clone(),
            clock: start.clock.clone(),
            counters: Arc::clone(start.counters),
        };
        let mut not_opened = None;
        let detector = detect::setup(
            game,
            start.hud,
            |profile| {
                GpuRegions::open(device, profile)
                    .inspect_err(|error| not_opened = Some(error.to_string()))
            },
            wiring,
        );
        self.detector_watch = match (&detector, not_opened) {
            (Some(detector), _) => Some(DetectorWatch::running(Arc::clone(detector.report()))),
            (None, Some(error)) => Some(DetectorWatch::failed(t!("detector.region_pass", error))),
            (None, None) => None,
        };
        detector
    }

    /// Switches the session's detector on or off (`crate::detect`, When).
    pub(crate) fn set_detector(&self, on: bool) {
        self.detector_on.store(on, Ordering::Relaxed);
    }

    /// A look at the session's detector (`DetectorWatch::look`); `None` without one, and while
    /// the stages are parked (module doc, Park).
    pub(crate) fn detector_look(
        &mut self,
        now: Timestamp,
    ) -> Option<Result<Option<Timestamp>, &str>> {
        if self.parked.is_some() {
            return None;
        }
        self.detector_watch.as_mut().map(|watch| watch.look(now))
    }

    #[cfg(test)]
    pub(crate) fn detector_on(&self) -> bool {
        self.detector_on.load(Ordering::Relaxed)
    }

    /// The session's detector watch, as a test sets it up.
    #[cfg(test)]
    pub(crate) fn watch_detector(&mut self, watch: DetectorWatch) {
        self.detector_watch = Some(watch);
    }

    /// A session without its threads: a ring and specs the test fills, no device, capture,
    /// encoder or audio. The control thread's clip saves run on it unchanged; a recording's feeds
    /// stay open on it until the recording stops ([`feeds::Took`]); it parks its ring,
    /// and a resume opens nothing but a fake capture the test gave it ([`Live::fake_capture`]),
    /// and fails while refusals are left ([`Live::refuse_resumes`]).
    #[cfg(test)]
    pub(crate) fn without_threads(ring: Arc<SharedRing>, specs: Arc<SessionSpecs>) -> Self {
        Self::without_threads_from(ring, specs, Timestamp::default())
    }

    /// [`Live::without_threads`] whose stages began at `began`.
    #[cfg(test)]
    pub(crate) fn without_threads_from(
        ring: Arc<SharedRing>,
        specs: Arc<SessionSpecs>,
        began: Timestamp,
    ) -> Self {
        Self {
            luid: 0,
            started: began,
            began,
            parked: None,
            resume: None,
            chosen: None,
            threadless: Some(feeds::Took::default()),
            refused_resumes: 0,
            fake_capture: None,
            ring,
            spill: None,
            shrink: None,
            held: None,
            rate_changed: None,
            specs,
            encoder_health: Arc::new(EncoderHealth::default()),
            loss: Arc::new(DeviceLoss::default()),
            output: Arc::new(OutputSize::default()),
            rebuild: None,
            feed: None,
            audio_feed: None,
            detector_on: Arc::new(AtomicBool::new(false)),
            detector_watch: None,
            content: Arc::new(ContentWatch::default()),
            tone: Arc::new(ToneLatch::default()),
            capture: None,
            convert: None,
            encode: None,
            audio: None,
        }
    }

    /// The next `tries` resume tries of a buffer without threads fail as the device rebuild's
    /// test seam fails a rebuild (`frame::encode::seam::refuse_rebuilds`). The seam is
    /// process-wide; the control tests run in parallel, so each buffer counts its own.
    #[cfg(test)]
    pub(crate) fn refuse_resumes(&mut self, tries: u32) {
        self.refused_resumes = tries;
    }

    /// Gives a buffer without threads a running fake capture, which its parks, resumes and stop
    /// handle as the real one ([`capture`]); returns what the fake counts.
    #[cfg(test)]
    pub(crate) fn fake_capture(&mut self) -> Arc<capture::fake::Log> {
        let (slot, log) = capture::fake::Slot::running();
        self.fake_capture = Some(slot);
        log
    }

    /// The fake capture's state: `None` without a session, else whether it hands frames on.
    #[cfg(test)]
    pub(crate) fn fake_capture_runs(&self) -> Option<bool> {
        self.fake_capture.as_ref().and_then(capture::fake::Slot::state)
    }

    /// When the encoder's rate control last changed in this session ([`changes`], Sidecars).
    pub(crate) fn rate_changed(&self) -> Option<Timestamp> {
        self.rate_changed
    }

    /// The adapter the session runs on.
    pub(crate) fn luid(&self) -> u64 {
        self.luid
    }

    pub(crate) fn ring(&self) -> &Arc<SharedRing> {
        &self.ring
    }

    pub(crate) fn specs(&self) -> &Arc<SessionSpecs> {
        &self.specs
    }

    pub(crate) fn encoder_health(&self) -> &Arc<EncoderHealth> {
        &self.encoder_health
    }

    /// The capture as the health tick sees it.
    pub(crate) fn capture_health(&self) -> Option<CaptureHealth> {
        let capture = self.capture.as_ref()?.running()?;
        let visible = capture.target().visibility() == TargetVisibility::Visible;
        Some(CaptureHealth {
            visible,
            // A kept session's last frame may be from before its park: the stages began later.
            last_frame: capture.stats().last_frame.map_or(self.started, |at| at.max(self.started)),
            uniform_for: self.content.uniform_for(),
        })
    }

    /// The capture session while it runs, for the health tick's rebuilds (`crate::health`,
    /// Rebuild; `bsp_capture` module `session`, Colour); `None` while parked or without one.
    pub(crate) fn running_capture(&mut self) -> Option<&mut CaptureSession> {
        self.capture.as_mut().and_then(capture::Capture::running_mut)
    }

    /// The running audio tracks, for health: lost devices and the whole-system fallback.
    pub(crate) fn audio(&self) -> Option<&AudioTracks> {
        self.audio.as_ref()
    }

    /// The tick's share of the statistics: the ring's fill and the captures' glitches.
    pub(crate) fn publish(&mut self, counters: &StageCounters) -> OuterStats {
        if let Some(audio) = self.audio.as_mut() {
            audio.publish_glitches(counters);
        }
        self.ring.outer()
    }

    /// Stops everything that runs (module doc, Stop).
    pub(crate) fn stop(mut self, counters: &StageCounters) {
        // A recording's feed ends with the session.
        drop(self.stop_video());
        self.tone.log_run();
        if let Some(audio) = self.audio.take() {
            audio.stop(counters);
        }
        // The spill thread ends once the ring is gone, so the ring goes first; were it still
        // shared, waiting for the thread would wait for its last holder.
        let spill = self.spill.take();
        match (Arc::into_inner(self.ring), spill) {
            (Some(ring), Some(spill)) => {
                spill::log_session(&ring.outer().ring);
                drop(ring);
                spill.join();
            }
            (None, Some(_)) => tracing::error!("the ring outlives its session; so does its file"),
            (_, None) => {}
        }
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;

#[cfg(test)]
mod park_tests;

/// What the stages that begin from `start` on `recording` capture ([`capture`], Target).
fn wanted(start: LiveStart<'_>, recording: &RecordingSettings) -> capture::Wanted {
    capture::Wanted {
        source: recording.capture,
        window: start.sighting.hwnd,
        monitor: start.sighting.monitor,
        options: config::capture_options(recording),
    }
}

/// The device on the adapter of the one rule (module doc, Start).
fn open_device(choice: AdapterChoice) -> Result<GpuDevice, String> {
    if choice != AdapterChoice::HighPerformance {
        match GpuDevice::new(choice) {
            Ok(device) => return Ok(device),
            Err(error) => tracing::warn!("the chosen GPU did not open, using the default: {error}"),
        }
    }
    GpuDevice::new(AdapterChoice::HighPerformance)
        .map_err(|e| t!("video.gpu", error = e.to_string()))
}
