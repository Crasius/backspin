//! A run's buffer resumed (`super`, module doc, Start, Resume and A failed resume): the run's
//! codec and 4:4:4, decided at its start for its adapter ([`Chosen`]), and the resume tries that
//! start the audio tracks and the video stages again on them, on the device rebuild's schedule.

use std::sync::Arc;

use bsp_gpu::{AdapterChoice, AdapterInfo, GpuDevice};
use bsp_i18n::t;
use bsp_model::clip::{AudioTrackKind, VideoCodec};
use bsp_model::control::EncodeSupport;
use bsp_model::settings::RecordingSettings;
use bsp_model::time::Clock;

#[cfg(test)]
use super::threadless;
use super::{Live, LiveStart, Resume, capture, feeds, open_device};
use crate::devices::Asked;
use crate::frame::encode::{self, ChromaGpu};
use crate::health::{self, REBUILD_TRIES, RebuildStep};

/// The codec and 4:4:4 of a run, and the adapter they were decided for.
#[derive(Clone, Copy, Debug)]
pub(super) struct Chosen {
    luid: u64,
    codec: VideoCodec,
    full_chroma: bool,
}

#[cfg(test)]
impl Chosen {
    pub(super) const fn codec(self) -> VideoCodec {
        self.codec
    }
}

/// What a card says of itself for a run's codec and 4:4:4 ([`decide`]).
#[derive(Clone, Debug)]
pub(crate) struct Card {
    pub(crate) adapter: AdapterInfo,
    pub(crate) encode: EncodeSupport,
    /// It writes the AYUV picture.
    pub(crate) converts: bool,
}

impl Card {
    /// Asks the encoder of `device`, on this thread, through the GPU vendor's native SDK, before
    /// the video thread opens its session: one encoder session at a time.
    fn ask(device: &GpuDevice) -> Self {
        let encode = crate::devices::asked_of(device).unwrap_or_else(|error| {
            tracing::warn!("the encoder did not name its codecs: {error}");
            EncodeSupport::default()
        });
        let converts = device.writes_full_chroma().is_ok();
        Self { adapter: device.adapter().clone(), encode, converts }
    }
}

/// The resume a parked buffer waits for, on the device rebuild's schedule (module doc, A
/// failed resume); whether the stages run again now.
pub(super) fn follow(live: &mut Live, start: LiveStart<'_>) -> bool {
    let now = start.clock.now();
    let Some(resume) = live.resume else { return false };
    let Resume { since, tries, given_up } = resume;
    let game = start.sighting.game.as_str();
    match health::device_rebuild(since, tries, now) {
        RebuildStep::Wait => false,
        RebuildStep::GiveUp if given_up => false,
        RebuildStep::GiveUp => {
            tracing::error!("the capture of {game} did not come back after {REBUILD_TRIES} tries");
            live.encoder_health.set(Some(t!("video.resume_given_up", game, tries = REBUILD_TRIES)));
            live.resume = Some(Resume { given_up: true, ..resume });
            feeds::cut_waiting(live);
            false
        }
        RebuildStep::Try => {
            let tries = tries + 1;
            match resume_stages(live, start) {
                Ok((luid, failed)) => {
                    for (track, reason) in failed {
                        tracing::warn!(
                            "the {} audio track did not resume: {reason}",
                            track.text().source()
                        );
                    }
                    live.luid = luid;
                    live.parked = None;
                    live.resume = None;
                    live.began = now;
                    live.encoder_health.set(None);
                    feeds::hand_waiting(live);
                    true
                }
                Err(error) => {
                    tracing::warn!("the capture of {game} did not resume: {error}");
                    live.resume = Some(Resume { tries, ..resume });
                    live.encoder_health.set(Some(t!(
                        "video.resuming",
                        game,
                        error,
                        tries,
                        most = REBUILD_TRIES
                    )));
                    false
                }
            }
        }
    }
}

/// One resume try (module doc, Resume): the audio tracks, then the video stages on the kept
/// capture's device or a new one, on the run's codec and chroma where they are that adapter's. A
/// try that fails stops what it started and parks the capture again, so the buffer stays parked as
/// it was.
fn resume_stages(
    live: &mut Live,
    start: LiveStart<'_>,
) -> Result<(u64, Vec<(AudioTrackKind, String)>), String> {
    #[cfg(test)]
    if live.threadless.is_some() {
        let resumed = threadless::resume_video(live, start);
        return ended(live, start, resumed, Vec::new());
    }
    let failed = live.start_audio(start);
    let resumed = encode::seam::rebuild_refused()
        .map_or_else(|| resume_device(live, start), Err)
        .and_then(|device| {
            let recording = resumed_recording(live, device.luid(), start, || Card::ask(&device));
            live.start_video(&device, start, recording)?;
            Ok(device.luid())
        });
    ended(live, start, resumed, failed)
}

/// The end of a resume try: the adapter's LUID and the audio tracks that did not open, or the
/// try's error after what started stopped and the capture parked again.
fn ended(
    live: &mut Live,
    start: LiveStart<'_>,
    resumed: Result<u64, String>,
    failed: Vec<(AudioTrackKind, String)>,
) -> Result<(u64, Vec<(AudioTrackKind, String)>), String> {
    match resumed {
        Ok(luid) => Ok((luid, failed)),
        Err(error) => {
            drop(live.park_video());
            if let Some(audio) = live.audio.take() {
                audio.stop(start.counters);
            }
            Err(error)
        }
    }
}

/// The device a resume try builds the stages on: the kept capture's when it can serve the
/// resume, else a new one for the run's adapter (`super::capture`, When a new session starts), or
/// for the default one when that is gone. A loss the parked stages saw, or a removal the kept
/// device reports now, counts as lost.
fn resume_device(live: &mut Live, start: LiveStart<'_>) -> Result<Arc<GpuDevice>, String> {
    let lost = live.loss.removal().is_some()
        || live.capture.as_ref().is_some_and(|kept| kept.device().removal().is_some());
    let wanted = super::wanted(start, &start.settings.recording);
    match capture::kept_device(&mut live.capture, &wanted, lost) {
        Some(device) => Ok(device),
        None => open_device(AdapterChoice::Luid(live.luid)).map(Arc::new),
    }
}

/// The recording settings the session's stages are built on: the settings' own with a
/// codec this GPU encodes and that its test did not find broken, and 4:4:4 only where it is also
/// played back in hardware (`frame::encode`, Codec and 4:4:4), kept as the run's for its resumes
/// (module doc, Resume).
pub(super) fn session_recording(
    live: &mut Live,
    device: &GpuDevice,
    start: LiveStart<'_>,
) -> RecordingSettings {
    decide(live, &Card::ask(device), start)
}

/// The run's codec and 4:4:4 on `card`; its answer goes to the encoder's health under its name.
fn decide(
    live: &mut Live,
    card: &Card,
    LiveStart { settings, devices, .. }: LiveStart<'_>,
) -> RecordingSettings {
    let mut recording = settings.recording;
    let AdapterInfo { luid, driver, ref name, .. } = card.adapter;
    let asked = Asked { luid, driver, encode: devices.with_tests(card.encode, &card.adapter) };
    recording.codec = live.encoder_health.choose(recording.codec, asked);
    let gpu = ChromaGpu { name, driver, converts: card.converts };
    recording.full_chroma = live.encoder_health.choose_chroma(
        recording.full_chroma,
        recording.codec,
        gpu,
        &settings.playback,
    );
    let RecordingSettings { codec, full_chroma, .. } = recording;
    live.chosen = Some(Chosen { luid, codec, full_chroma });
    recording
}

/// The recording settings a resume builds the stages on: the settings in force with the run's
/// codec and 4:4:4 while the adapter `luid` is the one they were decided for; another one is asked
/// (module doc, Resume).
pub(super) fn resumed_recording(
    live: &mut Live,
    luid: u64,
    start: LiveStart<'_>,
    ask: impl FnOnce() -> Card,
) -> RecordingSettings {
    match live.chosen {
        Some(Chosen { luid: own, codec, full_chroma }) if own == luid => {
            RecordingSettings { codec, full_chroma, ..start.settings.recording }
        }
        _ => decide(live, &ask(), start),
    }
}
