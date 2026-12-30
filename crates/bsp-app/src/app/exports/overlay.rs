//! The app's side of "Save with overlay": the editor's exporter (`ui_editor::overlay_export`),
//! which starts an export worker and follows it (`super::worker`). Of the jobs the worker takes
//! this one asks for the clip as its source: its own codec, size, frame rate and bitrate, every
//! sound track copied, what add-ons draw over the clip burnt in.
//!
//! It is not a job of the export queue: it makes a library clip beside its source, the editor
//! shows its own bar for it in the Overlay section and holds a close of the window for it, and
//! it does not wait for a game. It has a worker of its own, followed on the editor's export thread, so
//! it can run beside an export of the queue.
//!
//! - **The notices** ([`follow`]): the frames encoded go to the watch, which wakes the page; the last
//!   one is the result. A worker that ends without one has crashed.
//! - **Cancel** is said by the watch the moment the user cancels.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_ipc::{ExportJob, ExportNotice, ExportStep, SoundAsk, VideoAsk, Words, Worker};
use bsp_model::clip::Films;
use ui_editor::overlay_export::{ExportDone, ExportFailure, ExportWatch, Exporter, OverlayExport};

use super::layers::{ForClip, Layers, NoLayers};
use super::worker;

/// The exporter of the shipped app: the recorder beside the app as the worker; what add-ons draw over
/// the clip comes through `layers`, in a file in `dir`.
pub fn exporter(dir: PathBuf, layers: Layers) -> Exporter {
    Arc::new(move |job, watch| export((&dir, &layers), job, watch))
}

/// The worker's job for the editor's `job`: the clip as its source, under `layers`.
fn job_of(job: &OverlayExport, layers: PathBuf) -> ExportJob {
    let (source, destination) = (job.source.clone(), job.name.video().to_owned());
    ExportJob {
        source,
        destination,
        range: None,
        video: VideoAsk::AsSource,
        sound: SoundAsk::copy_all(),
        layers: Some(layers),
    }
}

/// One export from its start to the worker's end (module doc).
fn export(
    (dir, layers): (&Path, &Layers),
    job: &OverlayExport,
    watch: &ExportWatch,
) -> Result<ExportDone, ExportFailure> {
    let clip = ForClip {
        clip: job.clip,
        source: job.source.clone(),
        range: None,
        overlay: job.overlay.clone(),
        films: job.films.clone(),
    };
    let drawn =
        layers.gather(clip, dir, |stop| watch.on_cancel(move || stop.now())).map_err(|why| {
            match why {
                NoLayers::Cancelled => ExportFailure::Cancelled,
                NoLayers::NoInput => ExportFailure::NoInput,
                NoLayers::NoFile => ExportFailure::Other,
            }
        })?;
    // Without a layer the new clip would only be the old one encoded again.
    let drawn = drawn.ok_or(ExportFailure::NothingToDraw)?;
    let own = job_of(job, drawn.path().to_path_buf());
    let words = Words::default();
    let cancels = words.clone();
    watch.on_cancel(move || cancels.cancel());
    let started = worker::start(own, Some(&job.name), &words);
    let mut worker = started.map_err(|_| ExportFailure::NoWorker)?;
    let ended = follow(&mut worker, watch, &job.films);
    worker::end(worker);
    drop(drawn);
    ended.unwrap_or_else(|| {
        if watch.is_cancelled() {
            return Err(ExportFailure::Cancelled);
        }
        tracing::warn!("export: the worker ended without a result");
        Err(ExportFailure::Other)
    })
}

/// Hears the worker's notices: the progress goes to `watch`, the result comes back; `None` when the
/// worker told none.
fn follow(
    worker: &mut Worker,
    watch: &ExportWatch,
    films: &Films,
) -> Option<Result<ExportDone, ExportFailure>> {
    let mut ended = None;
    while let Some(notice) = worker.hear() {
        match notice {
            // The bar counts encoded frames; the other steps of this job take no time.
            ExportNotice::Progress { step: ExportStep::Encoding, frames_done, frames, .. } => {
                watch.tell(frames_done, frames);
            }
            ExportNotice::Done { duration, .. } => ended = Some(Ok(ExportDone { duration })),
            ExportNotice::Failed { reason, detail } => {
                worker::log(reason, &detail);
                ended = Some(Err(failure(reason, films)));
            }
            // What the job was resolved to and its other steps.
            ExportNotice::Started { .. } | ExportNotice::Progress { .. } => {}
        }
    }
    ended
}

/// The worker's kind of failure as the editor words it; `films` lay over the clip.
fn failure(reason: bsp_ipc::ExportFailure, films: &Films) -> ExportFailure {
    match reason {
        bsp_ipc::ExportFailure::Cancelled => ExportFailure::Cancelled,
        bsp_ipc::ExportFailure::FullChroma => ExportFailure::FullChroma,
        bsp_ipc::ExportFailure::TenBit => ExportFailure::TenBit,
        // The editor words every decoder refusal as one.
        bsp_ipc::ExportFailure::Undecodable(_) => ExportFailure::NoDecoder,
        // The clip's own codec on a graphics card without it: no encoder for this clip.
        bsp_ipc::ExportFailure::NoEncoder | bsp_ipc::ExportFailure::NoCodec => {
            ExportFailure::NoEncoder
        }
        bsp_ipc::ExportFailure::DiskFull => ExportFailure::DiskFull,
        bsp_ipc::ExportFailure::Source => ExportFailure::Source,
        bsp_ipc::ExportFailure::Film(id) => ExportFailure::Film(films.title(id).to_owned()),
        // A size is not asked for here, and the folder is the clip's own.
        bsp_ipc::ExportFailure::TooLong
        | bsp_ipc::ExportFailure::Destination
        | bsp_ipc::ExportFailure::Other => ExportFailure::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bsp_model::settings::Plan;
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

    use super::super::worker::tests::telling;
    use super::*;

    fn encoding(frames_done: u64, frames: u64) -> ExportNotice {
        ExportNotice::Progress { step: ExportStep::Encoding, pass: 1, frames_done, frames }
    }

    fn plan() -> Plan {
        Plan {
            size: FrameSize::new(2560, 1440),
            frame_rate: FrameRate::fps(144),
            video_bitrate: Bitrate::from_mbps(50),
            sound_bitrate: Bitrate::from_kbps(384),
            bytes: ByteSize::from_bytes(60_000_000),
        }
    }

    #[test]
    fn the_progress_reaches_the_watch_and_the_last_notice_is_the_result() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let woken = Arc::clone(&wakes);
        let watch = ExportWatch::new(move || {
            woken.fetch_add(1, Ordering::Relaxed);
        });
        let mut worker = telling(&[
            ExportNotice::Started { plan: plan(), frames: 90 },
            encoding(45, 90),
            encoding(90, 90),
            ExportNotice::Progress {
                step: ExportStep::Writing,
                pass: 1,
                frames_done: 0,
                frames: 90,
            },
            ExportNotice::Done {
                frames: 90,
                duration: TimeSpan::from_secs(3),
                elapsed: TimeSpan::from_secs(1),
                bytes: ByteSize::from_bytes(59_430_207),
                passes: 1,
            },
        ]);
        let ended = follow(&mut worker, &watch, &Films::default());
        assert_eq!(ended, Some(Ok(ExportDone { duration: TimeSpan::from_secs(3) })));
        assert_eq!(watch.fraction(), Some(1.0));
        assert_eq!(wakes.load(Ordering::Relaxed), 2, "one wake per progress of the frames");
    }

    #[test]
    fn a_failure_keeps_its_kind_and_a_silent_worker_tells_nothing() {
        let watch = ExportWatch::new(|| {});
        let failed = |reason| {
            let detail = "the worker's own words".to_owned();
            follow(
                &mut telling(&[ExportNotice::Failed { reason, detail }]),
                &watch,
                &Films::default(),
            )
        };
        assert_eq!(failed(bsp_ipc::ExportFailure::NoEncoder), Some(Err(ExportFailure::NoEncoder)));
        assert_eq!(failed(bsp_ipc::ExportFailure::Cancelled), Some(Err(ExportFailure::Cancelled)));
        assert_eq!(failed(bsp_ipc::ExportFailure::NoCodec), Some(Err(ExportFailure::NoEncoder)));
        assert_eq!(failed(bsp_ipc::ExportFailure::Other), Some(Err(ExportFailure::Other)));
        assert_eq!(
            follow(&mut telling(&[]), &watch, &Films::default()),
            None,
            "a worker that crashed"
        );
        let half = &mut telling(&[encoding(1, 9)]);
        assert_eq!(follow(half, &watch, &Films::default()), None, "killed after its first frames");
    }
}
