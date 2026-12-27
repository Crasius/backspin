//! The codec check: this binary started with the arguments of a [`CodecCheck`] (the messages
//! are `bsp_ipc::protocol::codec_check`). Like the export worker ([`crate::export`]) it
//! is not the recorder: it tries one codec ([`bsp_engine::export::codec_check`]) on the graphics
//! card the arguments name and ends with the verdict as its exit code.

use std::process::ExitCode;

use bsp_engine::export::ExportError;
use bsp_engine::export::codec_check::{self, CheckError};
use bsp_ipc::{CodecCheck, CodecVerdict};
use bsp_model::time::QpcClock;

use crate::process;

/// Runs `check`; the reason of a failure goes to standard output, which the app logs.
pub fn run(check: &CodecCheck) -> ExitCode {
    let _tuning = process::tune();
    let (codec, gpu) = (check.codec, check.gpu.as_ref());
    let tried = codec_check::run(codec, gpu, &std::env::temp_dir(), &QpcClock);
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
    use bsp_model::clip::VideoCodec;

    use super::*;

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
