//! A run's buffer resumed (`super`, module doc, Start, Resume and A failed resume): the run's
//! codec and 4:4:4, decided once at its start, and the resume tries that start the audio tracks
//! and the video stages again on the run's adapter, codec and chroma, on the device rebuild's
//! schedule.

use std::sync::Arc;

use bsp_gpu::{AdapterChoice, GpuDevice};
use bsp_i18n::t;
use bsp_model::clip::AudioTrackKind;
use bsp_model::control::EncodeSupport;
use bsp_model::settings::{RecordingSettings, Settings};
use bsp_model::time::Clock;

use super::{Live, LiveStart, Resume, capture, feeds, open_device};
#[cfg(test)]
use crate::frame::encode::DeviceLoss;
use crate::frame::encode::{self, ChromaGpu};
use crate::health::{self, REBUILD_TRIES, RebuildStep};

/// The resume a parked buffer waits for, on the device rebuild's schedule (module doc, A
/// failed resume); the adapter's LUID once the stages run again.
pub(super) fn follow(live: &mut Live, start: LiveStart<'_>) -> Option<u64> {
    let now = start.clock.now();
    let resume = live.resume?;
    let Resume { since, tries, given_up } = resume;
    let game = start.sighting.game.as_str();
    match health::device_rebuild(since, tries, now) {
        RebuildStep::Wait => None,
        RebuildStep::GiveUp if given_up => None,
        RebuildStep::GiveUp => {
            tracing::error!("the capture of {game} did not come back after {REBUILD_TRIES} tries");
            live.encoder_health.set(Some(t!("video.resume_given_up", game, tries = REBUILD_TRIES)));
            live.resume = Some(Resume { given_up: true, ..resume });
            feeds::cut_waiting(live);
            None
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
                    Some(luid)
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
                    None
                }
            }
        }
    }
}

/// One resume try (module doc, Resume): the audio tracks, then the video stages on the kept
/// capture's device or a new one for the run's adapter, on the run's codec and chroma. A try
/// that fails stops what it started and parks the capture again, so the buffer stays parked as
/// it was.
fn resume_stages(
    live: &mut Live,
    start: LiveStart<'_>,
) -> Result<(u64, Vec<(AudioTrackKind, String)>), String> {
    #[cfg(test)]
    if live.threadless.is_some() {
        let resumed = threadless_video(live);
        return ended(live, start, resumed, Vec::new());
    }
    let failed = live.start_audio(start);
    let recording = kept_recording(live, start.settings);
    let resumed = encode::seam::rebuild_refused()
        .map_or_else(|| resume_device(live, start, &recording), Err)
        .and_then(|device| {
            live.start_video(&device, start, recording)?;
            Ok(device.luid())
        });
    ended(live, start, resumed, failed)
}

/// The video half of a resume try of a test's buffer without threads: refused while refusals
/// are left (`Live::refuse_resumes`), else its fake capture, if any, is taken as
/// `Live::start_video` takes the real one.
#[cfg(test)]
fn threadless_video(live: &mut Live) -> Result<u64, String> {
    if live.refused_resumes > 0 {
        live.refused_resumes -= 1;
        return Err("the test refused the device".to_owned());
    }
    // As `start_video` does: a loss of the parked stages' device stays behind.
    live.loss = Arc::new(DeviceLoss::default());
    if let Some(fake) = live.fake_capture.as_mut() {
        fake.take()?;
    }
    Ok(live.luid)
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
/// resume, else a new one for the run's adapter (`super::capture`, When a new session starts).
/// A loss the parked stages saw, or a removal the kept device reports now, counts as lost.
fn resume_device(
    live: &mut Live,
    start: LiveStart<'_>,
    recording: &RecordingSettings,
) -> Result<Arc<GpuDevice>, String> {
    let lost = live.loss.removal().is_some()
        || live.capture.as_ref().is_some_and(|kept| kept.device().removal().is_some());
    let wanted = super::wanted(start, recording);
    match capture::kept_device(&mut live.capture, &wanted, lost) {
        Some(device) => Ok(device),
        None => open_device(AdapterChoice::Luid(live.luid)).map(Arc::new),
    }
}

/// The recording settings the session's stages are built on: the settings' own with a
/// codec this GPU encodes and that its test did not find broken, and 4:4:4 only where it is also played back in hardware
/// (`frame::encode`, Codec and 4:4:4), kept as the run's for its resumes (module doc,
/// Resume). The encoder is asked on this thread, through the GPU vendor's native SDK,
/// before the encoder thread opens its session: one encoder session at a time.
pub(super) fn session_recording(
    live: &mut Live,
    device: &GpuDevice,
    LiveStart { settings, devices, .. }: LiveStart<'_>,
) -> RecordingSettings {
    let mut recording = settings.recording;
    let support = crate::devices::asked_of(device).unwrap_or_else(|error| {
        tracing::warn!("the encoder did not name its codecs: {error}");
        EncodeSupport::default()
    });
    let adapter = device.adapter();
    let support = devices.with_tests(support, adapter);
    recording.codec = live.encoder_health.choose(recording.codec, support);
    let gpu = ChromaGpu {
        name: &adapter.name,
        driver: adapter.driver,
        converts: device.writes_full_chroma().is_ok(),
    };
    recording.full_chroma = live.encoder_health.choose_chroma(
        recording.full_chroma,
        recording.codec,
        gpu,
        &settings.playback,
    );
    live.chosen = Some((recording.codec, recording.full_chroma));
    recording
}

/// The recording settings a resume builds the stages on: the settings in force with the
/// run's codec and 4:4:4 (module doc, Resume).
fn kept_recording(live: &Live, settings: &Settings) -> RecordingSettings {
    let mut recording = settings.recording;
    if let Some((codec, full_chroma)) = live.chosen {
        recording.codec = codec;
        recording.full_chroma = full_chroma;
    }
    recording
}
