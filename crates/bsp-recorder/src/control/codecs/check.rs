//! One codec tried on one graphics card, in a process of its own: this binary started with
//! `--check-codec`. It encodes a short test picture with the card the arguments name, plays it
//! back ([`bsp_engine::export::codec_check`]) and ends.
//!
//! A driver can claim a codec and still fail it, so what the driver says is not enough. One that
//! crashes or hangs in the check takes that codec's process with it and never the recorder.
//!
//! - **Both ends are here.** [`CheckProcess`] starts the process from the recorder and [`run`] is
//!   what it does. The answer is the exit code; any other code is a check that died, which is a
//!   codec that does not record. Standard output has the reason, for the recorder's log.
//! - **The card** comes with the start and not from the settings file: a test the user asks for
//!   can be about a card that a running game still holds back.
//! - **When** a codec is tried, and what follows from it, is the parent module's, which
//!   drives this through [`TestCodecs`].

use std::ffi::OsString;
use std::io::{Read as _, Write as _};
use std::process::{Child, ExitCode};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bsp_engine::export::ExportError;
use bsp_engine::export::codec_check::{self, CheckError};
use bsp_model::clip::VideoCodec;
use bsp_model::control::codec_test::CodecVerdict;
use bsp_model::settings::GpuChoice;
use bsp_model::time::QpcClock;
use tracing::warn;

use crate::{platform, process};

/// The argument that makes this binary a codec check; the codec's word follows it, then the chosen
/// graphics card as JSON, if the user chose one.
const ARG: &str = "--check-codec";

/// How long one check may take. Ours: it takes about a second; a driver that hangs must not hold
/// the test for ever.
const CHECK_TIME: Duration = Duration::from_secs(15);

/// One codec to try on one graphics card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecCheck {
    pub codec: VideoCodec,
    /// The settings' graphics card; `None` is the one that runs the games.
    pub gpu: Option<GpuChoice>,
}

impl CodecCheck {
    /// The command line that starts it.
    fn args(&self) -> serde_json::Result<Vec<String>> {
        let mut args = vec![ARG.to_owned(), word(self.codec).to_owned()];
        if let Some(gpu) = &self.gpu {
            args.push(serde_json::to_string(gpu)?);
        }
        Ok(args)
    }

    /// The check whose arguments follow [`ARG`]; `None` for a codec or a card this build cannot
    /// read.
    fn of_args(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        let codec = of_word(args.next()?.to_str()?)?;
        let gpu = match args.next() {
            Some(gpu) => Some(serde_json::from_str(gpu.to_str()?).ok()?),
            None => None,
        };
        Some(Self { codec, gpu })
    }
}

/// `codec` on the check's command line.
const fn word(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::Av1 => "av1",
        VideoCodec::Hevc => "hevc",
        VideoCodec::H264 => "h264",
    }
}

/// The codec whose [`word`] is `given`.
fn of_word(given: &str) -> Option<VideoCodec> {
    [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264]
        .into_iter()
        .find(|codec| word(*codec) == given)
}

/// Runs the check a command line asks for; `None` for any other start. Arguments it cannot read
/// fail: they never start a recorder.
pub fn run(mut args: impl Iterator<Item = OsString>) -> Option<ExitCode> {
    args.find(|arg| arg == ARG)?;
    let Some(CodecCheck { codec, gpu }) = CodecCheck::of_args(args) else {
        return Some(ExitCode::FAILURE);
    };
    let _tuning = process::tune();
    let tried = codec_check::run(codec, gpu.as_ref(), &std::env::temp_dir(), &QpcClock);
    if let Err(error) = &tried {
        // A reader that is gone needs no reason.
        let _gone = writeln!(std::io::stdout(), "{error}");
    }
    Some(ExitCode::from(exit_code(verdict(&tried))))
}

fn verdict(tried: &Result<(), CheckError>) -> CodecVerdict {
    match tried {
        Ok(()) => CodecVerdict::Works,
        Err(CheckError::Recording(ExportError::NoCodec(_))) => CodecVerdict::Missing,
        Err(CheckError::Recording(_)) => CodecVerdict::RecordingFailed,
        Err(CheckError::Playback(_) | CheckError::Picture(_)) => CodecVerdict::PlaybackFailed,
    }
}

const fn exit_code(verdict: CodecVerdict) -> u8 {
    match verdict {
        CodecVerdict::Works => 0,
        CodecVerdict::Missing => 10,
        CodecVerdict::RecordingFailed => 11,
        CodecVerdict::PlaybackFailed => 12,
    }
}

/// The verdict of a check that ended with `code`, `None` when it was ended from outside.
fn of_exit(code: Option<i32>) -> CodecVerdict {
    [CodecVerdict::Works, CodecVerdict::Missing, CodecVerdict::PlaybackFailed]
        .into_iter()
        .find(|verdict| code == Some(i32::from(exit_code(*verdict))))
        .unwrap_or(CodecVerdict::RecordingFailed)
}

/// Tries codecs for the control loop: [`CheckProcess`] in the recorder, a fake in tests.
pub trait TestCodecs: Send + Sync {
    /// The name and the driver version of the graphics card the settings' `gpu` records on;
    /// `None` when there is none.
    fn card(&self, gpu: Option<&GpuChoice>) -> Option<(String, u64)>;

    /// Carries out `check` and blocks until it is over or `stop` ends it; `None` when it could
    /// not start or was stopped, which says nothing about the codec.
    fn test(&self, check: &CodecCheck, stop: &Stop) -> Option<CodecVerdict>;
}

/// The checks in processes of their own (module doc).
pub struct CheckProcess;

impl TestCodecs for CheckProcess {
    fn card(&self, gpu: Option<&GpuChoice>) -> Option<(String, u64)> {
        bsp_engine::recording_gpu(gpu)
            .inspect_err(|error| warn!("codec test: no graphics card: {error}"))
            .ok()
    }

    fn test(&self, check: &CodecCheck, stop: &Stop) -> Option<CodecVerdict> {
        let started = check.args().map_err(Into::into).and_then(platform::start_codec_check);
        let child = started
            .inspect_err(|error| warn!("codec test: the check did not start: {error}"))
            .ok()?;
        let (code, why) = stop.follow(child)?;
        let verdict = of_exit(code);
        if verdict.is_broken() {
            let codec = check.codec.label();
            warn!("codec test: {codec}: {verdict:?} (exit code {code:?}) {}", why.trim());
        }
        Some(verdict)
    }
}

/// Ends a codec test from another thread, the check it waits for included.
#[derive(Default)]
pub struct Stop {
    state: Mutex<Stopping>,
}

#[derive(Default)]
struct Stopping {
    is_stopped: bool,
    /// The check that runs now.
    check: Option<Child>,
}

impl Stop {
    fn state(&self) -> MutexGuard<'_, Stopping> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stop(&self) {
        let mut state = self.state();
        state.is_stopped = true;
        if let Some(check) = &mut state.check {
            // One that has just ended needs no end.
            let _ended = check.kill();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.state().is_stopped
    }

    /// Waits until `check` ends, at most [`CHECK_TIME`]: its exit code (`None` when its time ran
    /// out) and what it printed; `None` when it was stopped or cannot be waited for.
    fn follow(&self, check: Child) -> Option<(Option<i32>, String)> {
        let ended = platform::process_end(&check).ok()?;
        {
            let mut state = self.state();
            let is_stopped = state.is_stopped;
            let check = state.check.insert(check);
            if is_stopped {
                let _ended = check.kill();
            }
        }
        // Outside the lock, so `stop` can end the check meanwhile.
        let is_over = ended.wait(CHECK_TIME);
        let mut check = self.state().check.take()?;
        if !is_over {
            let _ended = check.kill();
        }
        let code = check.wait().ok()?.code().filter(|_| is_over);
        let mut printed = String::new();
        if let Some(mut out) = check.stdout.take() {
            let _unread = out.read_to_string(&mut printed);
        }
        (!self.is_stopped()).then_some((code, printed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verdict_comes_back_from_its_exit_code_and_a_died_check_is_a_failed_recording() {
        use CodecVerdict::{Missing, PlaybackFailed, RecordingFailed, Works};
        for verdict in [Works, Missing, RecordingFailed, PlaybackFailed] {
            assert_eq!(of_exit(Some(exit_code(verdict).into())), verdict);
        }
        // An access violation, a panic, a kill after the time ran out.
        for died in [Some(-1_073_741_819), Some(101), Some(1), None] {
            assert_eq!(of_exit(died), RecordingFailed, "{died:?}");
        }
    }

    #[test]
    fn a_codec_the_card_lacks_is_missing_and_every_other_failure_names_its_half() {
        let recording = |error| verdict(&Err(CheckError::Recording(error)));
        assert_eq!(recording(ExportError::NoCodec(VideoCodec::Av1)), CodecVerdict::Missing);
        let refused = ExportError::Encoder("refused".to_owned());
        assert_eq!(recording(refused), CodecVerdict::RecordingFailed);
        assert_eq!(verdict(&Err(CheckError::Picture(3))), CodecVerdict::PlaybackFailed);
        assert_eq!(verdict(&Ok(())), CodecVerdict::Works);
    }

    #[test]
    fn a_check_comes_back_from_its_command_line_with_its_card() {
        let named = GpuChoice { name: Some("NVIDIA \"GTX\" 1660 Super".to_owned()), luid: 9 };
        for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
            for gpu in [None, Some(named.clone()), Some(GpuChoice { name: None, luid: 7 })] {
                let check = CodecCheck { codec, gpu };
                let args = check.args().unwrap();
                let read = CodecCheck::of_args(args.iter().skip(1).map(OsString::from));
                assert_eq!(read, Some(check));
            }
        }
    }

    /// Regression: a check with a codec this build does not know started a second recorder.
    #[test]
    fn a_check_with_arguments_it_cannot_read_fails_and_any_other_start_is_none() {
        let started = |args: &[&str]| run(args.iter().map(OsString::from));
        for unread in [&["--check-codec"][..], &["--check-codec", "vp9"]] {
            assert_eq!(started(unread), Some(ExitCode::FAILURE), "{unread:?}");
        }
        assert_eq!(started(&["--check-codec", "hevc", "{"]), Some(ExitCode::FAILURE));
        assert_eq!(started(&["hevc"]), None);
        assert_eq!(started(&[]), None);
    }

    fn program(line: &str) -> Child {
        use std::os::windows::process::CommandExt as _;
        use std::process::{Command, Stdio};
        let mut command = Command::new("cmd");
        command.raw_arg(format!("/d /c {line}")).stdin(Stdio::piped()).stdout(Stdio::piped());
        command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        command.spawn().unwrap()
    }

    #[test]
    fn a_check_is_followed_to_its_code_and_a_stop_ends_one_that_would_not_end() {
        let ended = Stop::default().follow(program("echo recording: refused& exit 11"));
        assert_eq!(ended, Some((Some(11), "recording: refused\r\n".to_owned())));
        // This one waits for input that never comes, as a driver that hangs.
        let stop = Stop::default();
        let mut hanging = program("set /p line=");
        let _input = hanging.stdin.take();
        let followed = std::thread::scope(|scope| {
            let followed = scope.spawn(|| stop.follow(hanging));
            stop.stop();
            followed.join().unwrap()
        });
        assert_eq!(followed, None, "a stopped check says nothing about the codec");
    }
}
