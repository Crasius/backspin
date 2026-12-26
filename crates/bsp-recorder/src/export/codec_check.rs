//! The codec check: this binary started as `Backspin Recorder.exe --check-codec <codec>` (the
//! messages are `bsp_ipc::protocol::codec_check`). Like the export worker ([`crate::export`]) it
//! is not the recorder: it tries one codec ([`bsp_engine::export::codec_check`]) on the graphics
//! card the settings name and ends with the verdict as its exit code.

use std::ffi::OsString;
use std::process::ExitCode;

use bsp_engine::export::ExportError;
use bsp_engine::export::codec_check::{self, CheckError};
use bsp_ipc::{CODEC_CHECK_ARG, CodecVerdict, codec_of_word};
use bsp_model::clip::VideoCodec;
use bsp_model::time::QpcClock;
use bsp_store::{AppPaths, settings_file};

use crate::process;

/// The codec of a start as a codec check: the word after [`CODEC_CHECK_ARG`].
pub fn codec(mut args: impl Iterator<Item = OsString>) -> Option<VideoCodec> {
    args.find(|arg| arg == CODEC_CHECK_ARG)?;
    codec_of_word(args.next()?.to_str()?)
}

/// Tries `codec`; the reason of a failure goes to standard output, which the app logs.
pub fn run(codec: VideoCodec) -> ExitCode {
    let _tuning = process::tune();
    let adapter = AppPaths::for_user()
        .map(|paths| settings_file::load(&paths).settings.general.gpu)
        .unwrap_or_default();
    let tried = codec_check::run(codec, adapter.as_ref(), &std::env::temp_dir(), &QpcClock);
    if let Err(error) = &tried {
        use std::io::Write as _;
        // A reader that is gone needs no reason.
        let _gone = writeln!(std::io::stdout(), "{error}");
    }
    ExitCode::from(verdict(&tried).exit_code())
}

fn verdict(tried: &Result<(), CheckError>) -> CodecVerdict {
    match tried {
        Ok(()) => CodecVerdict::Works,
        Err(CheckError::Recording(ExportError::NoCodec(_))) => CodecVerdict::Missing,
        Err(CheckError::Recording(_)) => CodecVerdict::RecordingFailed,
        Err(CheckError::Playback(_) | CheckError::Picture(_)) => CodecVerdict::PlaybackFailed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(args: &[&str]) -> Option<VideoCodec> {
        codec(args.iter().map(OsString::from))
    }

    #[test]
    fn only_a_start_with_the_argument_and_a_known_codec_is_a_check() {
        assert_eq!(started(&["--check-codec", "hevc"]), Some(VideoCodec::Hevc));
        for other in [&["--check-codec"][..], &["--check-codec", "vp9"], &["hevc"], &[]] {
            assert_eq!(started(other), None, "{other:?}");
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
}
