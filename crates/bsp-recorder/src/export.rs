//! The export worker: this binary started as `Backspin Recorder.exe --export <job file>` (the
//! messages are `bsp_ipc::protocol::export`). It makes "Save with overlay" and every
//! export preset.
//!
//! It is not the recorder. It takes no single-instance marker, shows no tray icon, binds no
//! hotkey, opens no pipe and writes no log: it runs one export ([`bsp_engine::export`]) and
//! ends. The app starts it, so a recorder with a game's replay buffer keeps running beside it
//! and a fault in an export ends this process alone.
//!
//! - **Beside a game.** The process tunes itself as the recorder does ([`process::tune`]):
//!   below-normal priority and the CPU sets of the cache domain without V-Cache; `bsp-gpu` puts
//!   its device into the below-normal GPU class. So the game's frames go first, and
//!   the recorder's (PL-07).
//! - **Standard output** gets one line per notice, flushed: `started` with what the job was
//!   resolved to, the progress with its step and pass, then `done` or `failed`
//!   ([`ExportNotice`]). The exit code says the same once more.
//! - **Standard input** is read on a thread of its own (`bsp-export-stdin`): the word
//!   [`EXPORT_PAUSE`] makes the export wait before its next frame and [`EXPORT_RESUME`] lets it
//!   go on; [`EXPORT_CANCEL`] and the end of the stream both end the export, which then removes
//!   what it wrote. The thread is not joined: it sleeps in a read that only the app can end,
//!   and the process ends with the export.
//! - **The graphics card** is the one the settings name, read once from `settings.json`; its
//!   vendor's native SDK encodes.

use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bsp_engine::export::{
    Cause, Control, Cover, DecodeError, Event, ExportError, Job, Progress, Refusal, Report, Sound,
    Step, Video,
};
use bsp_ipc::{
    DecodeLack, EXPORT_ARG, EXPORT_CANCEL, EXPORT_PAUSE, EXPORT_RESUME, ExportFailure, ExportJob,
    ExportNotice, ExportStep, SoundAsk, Undecodable, VideoAsk,
};
use bsp_model::time::QpcClock;
use bsp_store::{AppPaths, settings_file};

use crate::process;

/// The job file of a start as an export worker: the argument after [`EXPORT_ARG`].
pub fn job_file(mut args: impl Iterator<Item = OsString>) -> Option<PathBuf> {
    args.find(|arg| arg == EXPORT_ARG)?;
    args.next().map(PathBuf::from)
}

/// Runs the export of `job_file` and reports on standard output (module doc).
pub fn run(job_file: &Path) -> ExitCode {
    // The tuning's result has no log to go to; an export at normal priority still works.
    let _tuning = process::tune();
    let adapter = AppPaths::for_user()
        .ok()
        .and_then(|paths| settings_file::load(&paths).settings.general.gpu_luid);
    let control = Arc::new(Control::new());
    let heard = Arc::clone(&control);
    // Without the thread no word is heard; the export still ends on its own.
    let _listener = std::thread::Builder::new()
        .name("bsp-export-stdin".to_owned())
        .spawn(move || listen(io::stdin().lock(), &heard));
    let mut out = io::stdout().lock();
    let text = std::fs::read_to_string(job_file);
    let notice = work(text, adapter, &control, &mut out, |job, control, told| {
        bsp_engine::export::run(job, &QpcClock, control, told)
    });
    let code = if matches!(notice, ExportNotice::Done { .. }) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    tell(&mut out, &notice);
    code
}

/// Reads the app's words from `input` until it ends or says cancel; both end the export
/// (module doc).
fn listen(input: impl BufRead, control: &Control) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        match line.trim() {
            EXPORT_CANCEL => break,
            EXPORT_PAUSE => control.pause(),
            EXPORT_RESUME => control.resume(),
            // Another version's word, or noise.
            _ => {}
        }
    }
    control.cancel();
}

/// Writes `notice` as one flushed line; a reader that is gone is the cancel's business.
fn tell(out: &mut impl Write, notice: &ExportNotice) {
    if let Ok(line) = notice.to_line() {
        let _reader_gone = writeln!(out, "{line}").and_then(|()| out.flush());
    }
}

/// The engine's job of the app's `job`, on the settings' `adapter`.
fn engine_job(job: ExportJob, adapter: Option<u64>) -> Job {
    let ExportJob { source, destination, range, video, sound, overlay, cover } = job;
    let video = match video {
        VideoAsk::AsSource => Video::AsSource,
        VideoAsk::Preset { codec, limit, picture, frame_rate } => {
            Video::Preset { codec, limit, picture, frame_rate }
        }
        VideoAsk::Recode { codec, rate, lines, fps } => Video::Recode { codec, rate, lines, fps },
    };
    let sound = match sound {
        SoundAsk::Copy { keep } => Sound::Copy { keep },
        SoundAsk::Mix { bitrate, gains } => Sound::Mix { bitrate, gains },
    };
    let cover = cover.map(|cover| Cover { pixels: cover.pixels, shown: cover.shown });
    Job { source, destination, range, video, sound, overlay, cover, adapter }
}

/// The notice of what the engine tells while it works.
fn notice_of(event: Event) -> ExportNotice {
    match event {
        Event::Started { plan, frames } => ExportNotice::Started { plan, frames },
        Event::Progress(Progress { step, pass, frames_done, frames }) => {
            let step = match step {
                Step::Reading => ExportStep::Reading,
                Step::Encoding => ExportStep::Encoding,
                Step::Writing => ExportStep::Writing,
            };
            ExportNotice::Progress { step, pass, frames_done, frames }
        }
    }
}

/// One export from the text of its job file: what it resolved to and its progress go to `out`
/// as they come, the last notice comes back. `adapter` is the settings' adapter; `export` is
/// the engine's export.
fn work(
    text: io::Result<String>,
    adapter: Option<u64>,
    control: &Control,
    out: &mut impl Write,
    export: impl FnOnce(&Job, &Control, &mut dyn FnMut(Event)) -> Result<Report, ExportError>,
) -> ExportNotice {
    let job = text
        .map_err(|error| error.to_string())
        .and_then(|text| ExportJob::from_json(&text).map_err(|error| error.to_string()));
    let job = match job {
        Ok(job) => engine_job(job, adapter),
        Err(detail) => return ExportNotice::Failed { reason: ExportFailure::Job, detail },
    };
    let mut told = |event: Event| tell(out, &notice_of(event));
    match export(&job, control, &mut told) {
        Ok(report) => ExportNotice::Done {
            frames: report.frames,
            duration: report.duration,
            elapsed: report.elapsed,
            bytes: report.bytes,
            passes: report.passes,
        },
        Err(error) => ExportNotice::Failed { reason: failure(&error), detail: error.to_string() },
    }
}

/// The kind of failure the app words for the user.
fn failure(error: &ExportError) -> ExportFailure {
    match error.cause() {
        Cause::Cancelled => ExportFailure::Cancelled,
        Cause::FullChroma => ExportFailure::FullChroma,
        Cause::TenBit => ExportFailure::TenBit,
        Cause::Undecodable(error) => ExportFailure::Undecodable(undecodable(error)),
        Cause::NoInput => ExportFailure::NoInput,
        Cause::NothingToDraw => ExportFailure::NothingToDraw,
        Cause::NoEncoder => ExportFailure::NoEncoder,
        Cause::NoCodec => ExportFailure::NoCodec,
        Cause::TooLong => ExportFailure::TooLong,
        Cause::Destination => ExportFailure::Destination,
        Cause::DiskFull => ExportFailure::DiskFull,
        Cause::Source => ExportFailure::Source,
        Cause::Other => ExportFailure::Other,
    }
}

/// The decoder's refusal as the app reads it for the decoder's own sentence.
const fn undecodable(error: DecodeError) -> Undecodable {
    match error {
        DecodeError::NoAdapter => Undecodable::NoAdapter,
        DecodeError::NoBackend { vendor } => Undecodable::NoBackend { vendor },
        DecodeError::Runtime(_) => Undecodable::Driver,
        DecodeError::Refused { codec, full_chroma, bit_depth, why } => {
            let lacks = match why {
                Refusal::Codec => DecodeLack::Codec,
                Refusal::FullChroma => DecodeLack::FullChroma,
                Refusal::BitDepth => DecodeLack::BitDepth,
                Refusal::Size => DecodeLack::Size,
            };
            Undecodable::Refused { codec, full_chroma, bit_depth, lacks }
        }
        DecodeError::Failed { .. } => Undecodable::Failed,
    }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::{InputOverlay, Trim, VideoCodec};
    use bsp_model::settings::{Limit, Picture, Plan, RateCap};
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize, FrameRate, FrameSize};

    use super::*;

    fn overlay_job() -> ExportJob {
        ExportJob {
            source: PathBuf::from(r"C:\Clips\clip.mp4"),
            destination: PathBuf::from(r"C:\Clips\clip (overlay).mp4"),
            range: None,
            video: VideoAsk::AsSource,
            sound: SoundAsk::copy_all(),
            overlay: Some(InputOverlay { on: true, ..InputOverlay::default() }),
            cover: None,
        }
    }

    fn preset_job() -> ExportJob {
        ExportJob {
            destination: PathBuf::from(r"C:\Clips\Exports\clip - Discord.mp4"),
            range: Some(Trim { start: TimeSpan::from_secs(2), end: TimeSpan::from_secs(30) }),
            video: VideoAsk::Preset {
                codec: VideoCodec::H264,
                limit: Limit::megabytes(20),
                picture: Picture::AsItFits,
                frame_rate: RateCap::AsItFits,
            },
            sound: SoundAsk::Mix { bitrate: Bitrate::from_kbps(128), gains: vec![100, 0] },
            overlay: None,
            cover: Some(bsp_ipc::Cover {
                pixels: PathBuf::from(r"C:\Temp\title.rgba"),
                shown: TimeSpan::from_secs(3),
            }),
            ..overlay_job()
        }
    }

    fn plan() -> Plan {
        Plan {
            size: FrameSize::new(1920, 1080),
            frame_rate: FrameRate::fps(60),
            video_bitrate: Bitrate::from_kbps(5_000),
            sound_bitrate: Bitrate::from_kbps(128),
            bytes: ByteSize::from_bytes(19_200_000),
        }
    }

    fn report() -> Report {
        Report {
            frames: 90,
            duration: TimeSpan::from_secs(3),
            elapsed: TimeSpan::from_secs(1),
            bytes: ByteSize::from_bytes(1_000),
            passes: 2,
            plan: plan(),
            pass_bytes: [1_200, 900, 0],
            rasters: 12,
            timings: bsp_engine::export::Timings::default(),
        }
    }

    fn lines(out: &[u8]) -> Vec<ExportNotice> {
        let text = String::from_utf8(out.to_vec()).unwrap();
        text.lines().map(|line| ExportNotice::from_line(line).unwrap()).collect()
    }

    #[test]
    fn only_a_start_with_the_export_argument_and_a_file_is_a_worker() {
        let args = |args: &[&str]| args.iter().map(OsString::from).collect::<Vec<_>>().into_iter();
        assert_eq!(
            job_file(args(&["--export", r"C:\Temp\job.json"])),
            Some(r"C:\Temp\job.json".into())
        );
        assert_eq!(job_file(args(&["--autostart"])), None);
        assert_eq!(job_file(args(&["--export"])), None, "no job file");
        assert_eq!(job_file(args(&[])), None);
    }

    #[test]
    fn the_job_reaches_the_engine_as_the_app_asked_for_it() {
        let job = engine_job(overlay_job(), Some(7));
        assert_eq!(job.adapter, Some(7), "the settings' graphics card");
        assert_eq!(job.destination, Path::new(r"C:\Clips\clip (overlay).mp4"));
        assert_eq!((job.video, job.range), (Video::AsSource, None));
        assert_eq!(job.sound, Sound::Copy { keep: vec![] });
        assert!(job.overlay.is_some_and(|overlay| overlay.on));
        let job = engine_job(preset_job(), None);
        let wanted = Video::Preset {
            codec: VideoCodec::H264,
            limit: Limit::megabytes(20),
            picture: Picture::AsItFits,
            frame_rate: RateCap::AsItFits,
        };
        assert_eq!((job.video, job.overlay, job.adapter), (wanted, None, None));
        let shown = TimeSpan::from_secs(3);
        assert_eq!(job.cover, Some(Cover { pixels: r"C:\Temp\title.rgba".into(), shown }));
        assert_eq!(job.range.map(|range| range.end), Some(TimeSpan::from_secs(30)));
        assert_eq!(job.sound, Sound::Mix { bitrate: Bitrate::from_kbps(128), gains: vec![100, 0] });
    }

    #[test]
    fn what_the_engine_tells_goes_out_line_by_line_and_the_report_comes_back() {
        let mut out = Vec::new();
        let control = Control::new();
        let text = preset_job().to_json().unwrap();
        let notice = work(Ok(text), Some(7), &control, &mut out, |job, _, told| {
            assert_eq!(job.adapter, Some(7));
            told(Event::Started { plan: plan(), frames: 90 });
            let progress = |step, pass, frames_done| {
                Event::Progress(Progress { step, pass, frames_done, frames: 90 })
            };
            told(progress(Step::Reading, 1, 90));
            told(progress(Step::Encoding, 1, 30));
            told(progress(Step::Encoding, 2, 90));
            told(progress(Step::Writing, 2, 0));
            Ok(report())
        });
        let progress = |step, pass, frames_done| ExportNotice::Progress {
            step,
            pass,
            frames_done,
            frames: 90,
        };
        assert_eq!(
            lines(&out),
            [
                ExportNotice::Started { plan: plan(), frames: 90 },
                progress(ExportStep::Reading, 1, 90),
                progress(ExportStep::Encoding, 1, 30),
                progress(ExportStep::Encoding, 2, 90),
                progress(ExportStep::Writing, 2, 0),
            ]
        );
        let done = ExportNotice::Done {
            frames: 90,
            duration: TimeSpan::from_secs(3),
            elapsed: TimeSpan::from_secs(1),
            bytes: ByteSize::from_bytes(1_000),
            passes: 2,
        };
        assert_eq!(notice, done);
        tell(&mut out, &notice);
        assert_eq!(lines(&out).last(), Some(&done));
    }

    #[test]
    fn a_failure_names_its_kind_and_a_job_that_does_not_read_runs_nothing() {
        let control = Control::new();
        let mut out = Vec::new();
        let text = overlay_job().to_json().unwrap();
        let failed = work(Ok(text.clone()), None, &control, &mut out, |_, _, _| {
            Err(ExportError::FullChroma)
        });
        let ExportNotice::Failed { reason, detail } = failed else { panic!("{failed:?}") };
        assert_eq!(reason, ExportFailure::FullChroma);
        assert!(detail.contains("4:4:4"), "{detail}");
        // A clip the graphics card does not decode: the refusal as the decoder said it.
        let refused = DecodeError::Refused {
            codec: VideoCodec::Av1,
            full_chroma: false,
            bit_depth: 8,
            why: Refusal::Codec,
        };
        let failed = work(Ok(text), None, &control, &mut out, |_, _, _| Err(refused.into()));
        let ExportNotice::Failed { reason, .. } = failed else { panic!("{failed:?}") };
        let lacks = DecodeLack::Codec;
        let said = Undecodable::Refused {
            codec: VideoCodec::Av1,
            full_chroma: false,
            bit_depth: 8,
            lacks,
        };
        assert_eq!(reason, ExportFailure::Undecodable(said));
        let unread = work(Ok("not a job".to_owned()), None, &control, &mut out, |_, _, _| {
            panic!("no export without its job")
        });
        assert!(matches!(unread, ExportNotice::Failed { reason: ExportFailure::Job, .. }));
        let missing = io::Error::from(io::ErrorKind::NotFound);
        let gone = work(Err(missing), None, &control, &mut out, |_, _, _| panic!("no job file"));
        assert!(matches!(gone, ExportNotice::Failed { reason: ExportFailure::Job, .. }));
        assert!(out.is_empty(), "no progress without frames");
        let full = || io::Error::from_raw_os_error(112);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        let (length, limit) = (TimeSpan::from_secs(760), ByteSize::from_bytes(20_000_000));
        let cases = [
            (ExportError::Write(full()), ExportFailure::DiskFull),
            (ExportError::Destination(full()), ExportFailure::DiskFull),
            (ExportError::Destination(denied), ExportFailure::Destination),
            (ExportError::Cancelled, ExportFailure::Cancelled),
            (ExportError::NoEncoder(String::new()), ExportFailure::NoEncoder),
            (ExportError::NoCodec(VideoCodec::Av1), ExportFailure::NoCodec),
            (ExportError::TooLong { length, limit }, ExportFailure::TooLong),
            (ExportError::TooLarge { bytes: limit, limit }, ExportFailure::TooLong),
            (ExportError::Picture("an even size"), ExportFailure::Source),
            (ExportError::Sound("48 kHz stereo in every track"), ExportFailure::Source),
        ];
        for (error, kind) in cases {
            assert_eq!(failure(&error), kind, "{error}");
        }
        let no_codec = ExportError::NoCodec(VideoCodec::Av1).to_string();
        assert!(no_codec.contains("AV1"), "the codec in the worker's words: {no_codec}");
    }

    #[test]
    fn the_apps_words_pause_resume_and_end_the_export() {
        let control = Control::new();
        listen(&b"noise\npause\n"[..], &control);
        assert!(control.is_paused(), "paused, and the input's end cancels the wait");
        assert!(control.is_cancelled());
        let control = Control::new();
        listen(&b"pause\r\nresume\r\ncancel\nmore\n"[..], &control);
        assert!(!control.is_paused() && control.is_cancelled(), "resumed, then the word");
        let control = Control::new();
        listen(&b""[..], &control);
        assert!(control.is_cancelled(), "the app is gone");
    }
}
