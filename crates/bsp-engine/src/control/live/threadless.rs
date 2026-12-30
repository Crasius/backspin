//! A test's buffer without threads: everything the control thread does with a run's buffer, with no
//! device, capture, encoder or audio behind it.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bsp_model::time::Timestamp;

use super::resume::{self, Card};
use super::{Live, LiveStart, capture};
use crate::clips::timeline::SessionSpecs;
use crate::frame::content::ContentWatch;
use crate::frame::encode::{DeviceLoss, EncoderHealth};
use crate::frame::pacing::OutputSize;
use crate::frame::tone::ToneLatch;
use crate::recording::AudioFeeds;
use crate::recording::feed::{FeedProducer, Stream};
use crate::ring::SharedRing;

/// The feeds a test's buffer without threads took ([`Live::without_threads`]), held as its encoder
/// and audio threads would hold them. A dropped feed is its stream's end, so without this the
/// recording's writer would end at once and report at a moment no test chose.
#[derive(Default)]
pub(super) struct Took {
    pub(super) video: Option<FeedProducer>,
    pub(super) audio: AudioFeeds,
}

impl Live {
    /// A session without its threads: a ring and specs the test fills, no device, capture,
    /// encoder or audio. The control thread's clip saves run on it unchanged; a recording's feeds
    /// stay open on it until the recording stops ([`Took`]); it parks its ring, and a resume opens
    /// nothing but a fake capture the test gave it ([`Live::fake_capture`]), and fails while
    /// refusals are left ([`Live::refuse_resumes`]).
    pub(crate) fn without_threads(ring: Arc<SharedRing>, specs: Arc<SessionSpecs>) -> Self {
        Self::without_threads_from(ring, specs, Timestamp::default())
    }

    /// [`Live::without_threads`] whose stages began at `began`.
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
            threadless: Some(Took::default()),
            refused_resumes: 0,
            card: None,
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
            audio_feeds: AudioFeeds::new(),
            detector_on: Arc::new(AtomicBool::new(false)),
            detector_watch: None,
            content: Arc::new(ContentWatch::default()),
            newest: Arc::default(),
            tone: Arc::new(ToneLatch::default()),
            capture: None,
            video: None,
            audio: None,
        }
    }

    /// A frame at `at` for the recording that runs, as the encoder hands it on; `false` when none
    /// takes it.
    pub(crate) fn record(&mut self, at: Timestamp, keyframe: bool) -> bool {
        let feed = self.threadless.as_mut().and_then(|took| took.video.as_mut());
        feed.is_some_and(|video| video.push(Stream::Video, at, keyframe, &[7; 64]))
    }

    /// The next `tries` resume tries of a buffer without threads fail as the device rebuild's
    /// test seam fails a rebuild (`frame::encode::seam::refuse_rebuilds`). The seam is
    /// process-wide; the control tests run in parallel, so each buffer counts its own.
    pub(crate) fn refuse_resumes(&mut self, tries: u32) {
        self.refused_resumes = tries;
    }

    /// The next resume of a buffer without threads runs on `card`, as when the run's own is gone.
    pub(crate) fn on_card(&mut self, card: Card) {
        self.card = Some(card);
    }

    /// Gives a buffer without threads a running fake capture, which its parks, resumes and stop
    /// handle as the real one (`super::capture`); returns what the fake counts.
    pub(crate) fn fake_capture(&mut self) -> Arc<capture::fake::Log> {
        let (slot, log) = capture::fake::Slot::running();
        self.fake_capture = Some(slot);
        log
    }

    /// The fake capture's state: `None` without a session, else whether it hands frames on.
    pub(crate) fn fake_capture_runs(&self) -> Option<bool> {
        self.fake_capture.as_ref().and_then(capture::fake::Slot::state)
    }
}

/// The video half of a resume try of a test's buffer without threads: refused while refusals
/// are left (`Live::refuse_resumes`), else its fake capture, if any, is taken as
/// `Live::start_video` takes the real one.
pub(super) fn resume_video(live: &mut Live, start: LiveStart<'_>) -> Result<u64, String> {
    if live.refused_resumes > 0 {
        live.refused_resumes -= 1;
        return Err("the test refused the device".to_owned());
    }
    // As `start_video` does: a loss of the parked stages' device stays behind.
    live.loss = Arc::new(DeviceLoss::default());
    if let Some(fake) = live.fake_capture.as_mut() {
        fake.take()?;
    }
    let Some(card) = live.card.clone() else { return Ok(live.luid) };
    let luid = card.adapter.luid;
    let _recording = resume::resumed_recording(live, luid, start, || card);
    Ok(luid)
}
