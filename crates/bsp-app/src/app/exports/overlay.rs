//! The app's side of "Save with overlay": the editor's exporter (`ui_editor::overlay_export`),
//! which starts an export worker and follows it (`super::worker`). Of the jobs the worker takes
//! this one asks for the clip as its source: its own codec, size, frame rate and bitrate, every
//! sound track copied, the overlay burnt in.
//!
//! It is not a job of the export queue: it makes a library clip beside its source, the editor
//! shows its own bar for it in the Overlay section and holds a close of the window for it, and
//! it does not wait for a game. It runs through the same worker program on the editor's export
//! thread, so it can run beside an export of the queue.
//!
//! - **The worker's standard output** is read line by line ([`follow`]): the frames encoded go
//!   to the watch, which wakes the page; the last notice is the result. A worker that ends
//!   without one has crashed, or was cancelled and killed.
//! - **Cancel** is the word on the worker's standard input, written by the watch the moment the
//!   user cancels.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_ipc::{ExportJob, ExportNotice, ExportStep, SoundAsk, VideoAsk};
use ui_editor::overlay_export::{ExportDone, ExportFailure, ExportWatch, Exporter, OverlayExport};

use super::queue::Word;
use super::worker::{self, NotStarted};

/// The exporter of the shipped app: the recorder beside the app as the worker, its job file in
/// `job_dir`.
pub fn exporter(job_dir: PathBuf) -> Exporter {
    Arc::new(move |job, watch| export(&job_dir, job, watch))
}

/// The worker's job for the editor's `job`: the clip as its source.
fn job_of(job: &OverlayExport) -> ExportJob {
    let OverlayExport { source, destination, overlay } = job.clone();
    ExportJob {
        source,
        destination,
        range: None,
        video: VideoAsk::AsSource,
        sound: SoundAsk::copy_all(),
        overlay: Some(overlay),
        cover: None,
    }
}

/// One export from its start to the worker's end (module doc).
fn export(
    job_dir: &Path,
    job: &OverlayExport,
    watch: &ExportWatch,
) -> Result<ExportDone, ExportFailure> {
    let (job_file, mut worker) =
        worker::start(job_dir, &job_of(job)).map_err(|not_started| match not_started {
            NotStarted::NoWorker => ExportFailure::NoWorker,
            NotStarted::NoJobFile => ExportFailure::Other,
        })?;
    if let Some(mut input) = worker.stdin.take() {
        watch.on_cancel(move || worker::write_word(&mut input, Word::Cancel));
    }
    let ended = worker.stdout.take().and_then(|output| follow(BufReader::new(output), watch));
    let status = worker.wait();
    drop(job_file);
    ended.unwrap_or_else(|| {
        if watch.is_cancelled() {
            return Err(ExportFailure::Cancelled);
        }
        tracing::warn!(?status, "export: the worker ended without a result");
        Err(ExportFailure::Other)
    })
}

/// Reads the worker's notices from `output` to its end: the progress goes to `watch`, the last
/// result comes back; `None` when the worker told none.
fn follow(output: impl BufRead, watch: &ExportWatch) -> Option<Result<ExportDone, ExportFailure>> {
    let mut ended = None;
    for line in output.lines() {
        let Ok(line) = line else { break };
        match ExportNotice::from_line(&line) {
            // The bar counts encoded frames; the other steps of this job take no time.
            Some(ExportNotice::Progress {
                step: ExportStep::Encoding,
                frames_done,
                frames,
                ..
            }) => {
                watch.tell(frames_done, frames);
            }
            Some(ExportNotice::Done { duration, .. }) => ended = Some(Ok(ExportDone { duration })),
            Some(ExportNotice::Failed { reason, detail }) => {
                if reason != bsp_ipc::ExportFailure::Cancelled {
                    tracing::warn!(?reason, %detail, "export: the worker failed");
                }
                ended = Some(Err(failure(reason)));
            }
            // What the job was resolved to and its other steps, another version's notice, or a
            // line that is none.
            Some(ExportNotice::Started { .. } | ExportNotice::Progress { .. }) | None => {}
        }
    }
    ended
}

/// The worker's kind of failure as the editor words it.
const fn failure(reason: bsp_ipc::ExportFailure) -> ExportFailure {
    match reason {
        bsp_ipc::ExportFailure::Cancelled => ExportFailure::Cancelled,
        bsp_ipc::ExportFailure::FullChroma => ExportFailure::FullChroma,
        bsp_ipc::ExportFailure::TenBit => ExportFailure::TenBit,
        // The editor words every decoder refusal as one.
        bsp_ipc::ExportFailure::Undecodable(_) => ExportFailure::NoDecoder,
        bsp_ipc::ExportFailure::NoInput => ExportFailure::NoInput,
        bsp_ipc::ExportFailure::NothingToDraw => ExportFailure::NothingToDraw,
        // The clip's own codec on a graphics card without it: no encoder for this clip.
        bsp_ipc::ExportFailure::NoEncoder | bsp_ipc::ExportFailure::NoCodec => {
            ExportFailure::NoEncoder
        }
        bsp_ipc::ExportFailure::DiskFull => ExportFailure::DiskFull,
        bsp_ipc::ExportFailure::Source => ExportFailure::Source,
        // A size is not asked for here, and the folder is the clip's own.
        bsp_ipc::ExportFailure::TooLong
        | bsp_ipc::ExportFailure::Destination
        | bsp_ipc::ExportFailure::Job
        | bsp_ipc::ExportFailure::Other => ExportFailure::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bsp_model::clip::InputOverlay;
    use bsp_model::settings::Plan;
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

    use super::*;

    fn lines(notices: &[ExportNotice]) -> String {
        notices.iter().map(|notice| notice.to_line().unwrap() + "\r\n").collect()
    }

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
        let told = lines(&[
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
        let noisy = format!("a line that is no notice\n{told}");
        let ended = follow(noisy.as_bytes(), &watch);
        assert_eq!(ended, Some(Ok(ExportDone { duration: TimeSpan::from_secs(3) })));
        assert_eq!(watch.fraction(), Some(1.0));
        assert_eq!(wakes.load(Ordering::Relaxed), 2, "one wake per progress of the frames");
    }

    #[test]
    fn a_failure_keeps_its_kind_and_a_silent_worker_tells_nothing() {
        let watch = ExportWatch::new(|| {});
        let failed = |reason| {
            let detail = "the worker's own words".to_owned();
            follow(lines(&[ExportNotice::Failed { reason, detail }]).as_bytes(), &watch)
        };
        assert_eq!(failed(bsp_ipc::ExportFailure::NoEncoder), Some(Err(ExportFailure::NoEncoder)));
        assert_eq!(failed(bsp_ipc::ExportFailure::Cancelled), Some(Err(ExportFailure::Cancelled)));
        assert_eq!(failed(bsp_ipc::ExportFailure::NoCodec), Some(Err(ExportFailure::NoEncoder)));
        assert_eq!(failed(bsp_ipc::ExportFailure::Job), Some(Err(ExportFailure::Other)));
        assert_eq!(follow(&b""[..], &watch), None, "a worker that crashed");
        let half = lines(&[encoding(1, 9)]);
        assert_eq!(follow(half.as_bytes(), &watch), None, "killed after its first frames");
    }

    #[test]
    fn the_editors_job_asks_for_the_clip_as_its_source() {
        let job = OverlayExport {
            source: PathBuf::from("clip.mp4"),
            destination: PathBuf::from("clip (2).mp4"),
            overlay: InputOverlay { on: true, ..InputOverlay::default() },
        };
        let asked = job_of(&job);
        assert_eq!((&asked.source, &asked.destination), (&job.source, &job.destination));
        assert_eq!(asked.overlay, Some(job.overlay));
        // Everything it presents, its own stream, every track.
        assert_eq!((asked.range, asked.video), (None, VideoAsk::AsSource));
        assert_eq!(asked.sound, SoundAsk::copy_all());
    }
}
