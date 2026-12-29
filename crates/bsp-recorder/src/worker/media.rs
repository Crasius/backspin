//! The export worker for add-ons: this binary started as `Backspin Recorder.exe --media <job file>`
//! by the add-on host (the messages are `bsp_ipc::protocol::media`, the jobs
//! `bsp_model::media_job`). It joins parts of clips into one video, copies a clip with other
//! sound in one track, or makes a picture of one frame.
//!
//! Everything else is as in [`export`](mod@super::export), whose words, tuning and graphics card it takes: a
//! process of its own beside a game, one job, one line per notice, and the end of its input ends
//! the job without a trace.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bsp_engine::export::{Control, ExportError, compose, resound, still};
use bsp_ipc::{ExportFailure, MEDIA_ARG, MediaNotice};
use bsp_model::media_job::{MediaJob, MediaMade};
use bsp_model::settings::GpuChoice;
use bsp_model::time::QpcClock;

use super::export;

/// The job file of a start as this worker: the argument after [`MEDIA_ARG`].
pub fn job_file(mut args: impl Iterator<Item = OsString>) -> Option<PathBuf> {
    args.find(|arg| arg == MEDIA_ARG)?;
    args.next().map(PathBuf::from)
}

/// Runs the job of `job_file` and reports on standard output (module doc).
pub fn run(job_file: &Path) -> ExitCode {
    let (adapter, control) = export::start();
    let mut out = io::stdout().lock();
    let text = std::fs::read_to_string(job_file);
    let notice = work(text, &mut out, |job, told| make(job, adapter.as_ref(), &control, told));
    tell(&mut out, &notice);
    if matches!(notice, MediaNotice::Made(_)) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn make(
    job: &MediaJob,
    adapter: Option<&GpuChoice>,
    control: &Control,
    told: &mut dyn FnMut(u32),
) -> Result<MediaMade, ExportError> {
    let watch = (&QpcClock as _, control);
    match job {
        MediaJob::Compose(job) => compose::run(job, adapter, watch, told),
        MediaJob::Resound(job) => resound::run(job, watch, told),
        MediaJob::Still(job) => still::run(job, adapter),
    }
}

/// Writes `notice` as one flushed line; a reader that is gone is the cancel's business.
fn tell(out: &mut impl Write, notice: &MediaNotice) {
    if let Ok(line) = notice.to_line() {
        let _reader_gone = writeln!(out, "{line}").and_then(|()| out.flush());
    }
}

/// One job from the text of its file: its progress goes to `out` as it comes, the last notice
/// comes back. `engine` does the work.
fn work(
    text: io::Result<String>,
    out: &mut impl Write,
    engine: impl FnOnce(&MediaJob, &mut dyn FnMut(u32)) -> Result<MediaMade, ExportError>,
) -> MediaNotice {
    let job = text
        .map_err(|error| error.to_string())
        .and_then(|text| MediaJob::from_json(&text).map_err(|error| error.to_string()));
    let job = match job {
        Ok(job) => job,
        Err(detail) => return MediaNotice::Failed { reason: ExportFailure::Job, detail },
    };
    let mut last = None;
    let mut told = |done| {
        if last.is_none_or(|last| last < done) {
            last = Some(done);
            tell(out, &MediaNotice::Progress(done));
        }
    };
    match engine(&job, &mut told) {
        Ok(made) => MediaNotice::Made(made),
        Err(error) => {
            MediaNotice::Failed { reason: export::failure(&error), detail: error.to_string() }
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::{AudioTrackKind, VideoCodec, VideoInfo};
    use bsp_model::media_job::ResoundJob;
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate};

    use super::*;

    #[test]
    fn a_job_tells_its_progress_line_by_line_and_a_failure_its_kind() {
        let job = MediaJob::Resound(ResoundJob {
            source: PathBuf::from(r"C:\Clips\clip.mp4"),
            destination: PathBuf::from(r"C:\Clips\clean.mp4"),
            track: AudioTrackKind::Microphone,
            sound: PathBuf::from(r"C:\Temp\sound.f32"),
        });
        let made = MediaMade {
            duration: TimeSpan::from_secs(3),
            bytes: ByteSize::from_bytes(1_000),
            video: VideoInfo {
                codec: VideoCodec::Av1,
                width: 1920,
                height: 1080,
                frame_rate: FrameRate::fps(60),
                bitrate: Bitrate::from_mbps(20),
                hdr: false,
            },
            tracks: vec![AudioTrackKind::Microphone],
            parts: Vec::new(),
        };
        let mut out = Vec::new();
        let text = job.to_json().unwrap();
        let notice = work(Ok(text.clone()), &mut out, |read, told| {
            assert_eq!(*read, job);
            for done in [10, 10, 500, 400, 1000] {
                told(done);
            }
            Ok(made.clone())
        });
        tell(&mut out, &notice);
        let lines = String::from_utf8(out).unwrap();
        let heard: Vec<_> =
            lines.lines().map(|line| MediaNotice::from_line(line).unwrap()).collect();
        let progress = MediaNotice::Progress;
        assert_eq!(heard, [progress(10), progress(500), progress(1000), MediaNotice::Made(made)]);

        let mut out = Vec::new();
        let failed = work(Ok(text), &mut out, |_, _| Err(ExportError::Cancelled));
        let is = |notice: &MediaNotice, kind| matches!(notice, MediaNotice::Failed { reason, .. } if *reason == kind);
        assert!(is(&failed, ExportFailure::Cancelled), "{failed:?}");
        let unread = work(Ok("{}".to_owned()), &mut out, |_, _| panic!("no work without a job"));
        assert!(is(&unread, ExportFailure::Job), "{unread:?}");
    }
}
