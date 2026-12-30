//! A test's buffer without threads: everything the control thread does with a run's buffer, with no
//! device, capture, encoder or audio behind it.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bsp_model::time::Timestamp;

use super::resume::{self, Card};
use super::{Live, LiveStart, capture};
use crate::audio::AudioTracks;
use crate::clips::timeline::SessionSpecs;
use crate::frame::content::ContentWatch;
use crate::frame::encode::{DeviceLoss, EncoderHealth};
use crate::frame::pacing::OutputSize;
use crate::frame::tone::ToneLatch;
use crate::frame::video::VideoStage;
use crate::recording::AudioFeeds;
use crate::recording::feed::{FeedProducer, Stream};
use crate::ring::SharedRing;
use crate::ring::order::{Answer, Answers, Wake, answers};

/// The feeds a test's buffer without threads took ([`Live::without_threads`]), held as its encoder
/// and audio threads would hold them. A dropped feed is its stream's end, so without this the
/// recording's writer would end at once and report at a moment no test chose.
#[derive(Default)]
pub(super) struct Took {
    pub(super) video: Option<FeedProducer>,
    pub(super) audio: AudioFeeds,
    /// What clips wait for, one answer per stream each, while the test gives them itself
    /// ([`Live::answer_by_hand`]).
    by_hand: Option<RefCell<Vec<Vec<Answer>>>>,
}

impl Took {
    /// [`super::stages::ask`] of a buffer without threads: nothing is on its way, unless the test
    /// says so.
    pub(super) fn ask(&self, wake: &Wake) -> Option<Arc<Answers>> {
        let asked = self.by_hand.as_ref()?;
        let (answer, answers) = answers(Arc::clone(wake));
        asked.borrow_mut().push(vec![answer.clone(), answer]);
        Some(answers)
    }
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
            reading: super::detector::Reading::default(),
            content: Arc::new(ContentWatch::default()),
            newest: Arc::default(),
            tone: Arc::new(ToneLatch::default()),
            capture: None,
            video: None,
            audio: None,
        }
    }

    /// A buffer of the test's own threads, which end as a run's do (`super::stages`).
    pub(crate) fn of_stages(
        (ring, specs): (Arc<SharedRing>, Arc<SessionSpecs>),
        video: VideoStage,
        audio: AudioTracks,
    ) -> Self {
        let stages = Self::without_threads(ring, specs);
        Self { threadless: None, video: Some(video), audio: Some(audio), ..stages }
    }

    /// A frame at `at` for the recording that runs, as the encoder hands it on; `false` when none
    /// takes it.
    pub(crate) fn record(&mut self, at: Timestamp, keyframe: bool) -> bool {
        let feed = self.threadless.as_mut().and_then(|took| took.video.as_mut());
        feed.is_some_and(|video| video.push(Stream::Video, at, keyframe, &[7; 64]))
    }

    /// From now on each clip waits for a picture and for sound until the test gives the answers it
    /// takes here ([`Live::asked`]).
    pub(crate) fn answer_by_hand(&mut self) {
        if let Some(took) = self.threadless.as_mut() {
            took.by_hand = Some(RefCell::default());
        }
    }

    /// The answers of the oldest clip that waits for the test: the video's and the sound's.
    pub(crate) fn asked(&self) -> Vec<Answer> {
        let asked = self.threadless.as_ref().and_then(|took| took.by_hand.as_ref());
        asked.map(|asked| asked.borrow_mut().remove(0)).expect("answers by hand")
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
