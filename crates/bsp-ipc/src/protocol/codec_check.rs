//! The messages between the app and a codec check: the recorder's binary started with the
//! arguments of a [`CodecCheck`], one process per codec. It encodes a short test picture with the
//! graphics card the arguments name, plays it back and ends. The card comes with the start and not
//! from the settings file: while a game runs, another card waits for the user's Apply and the file
//! still holds the old one.
//!
//! A driver can claim a codec and still fail it, so what the driver says is not enough. One that
//! crashes or hangs in the check takes that codec's process with it and nothing else.
//!
//! The answer is the exit code ([`CodecVerdict`]); any other code is a check that died, which is a
//! codec that does not record. Standard output has the reason in the worker's words, for the log.

use std::ffi::OsString;

use bsp_model::clip::VideoCodec;
use bsp_model::settings::GpuChoice;

/// The argument that makes the recorder's binary a codec check; the codec's word follows it, then
/// the chosen graphics card as JSON, if the user chose one.
const ARG: &str = "--check-codec";

/// One codec to try on one graphics card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecCheck {
    pub codec: VideoCodec,
    /// The settings' graphics card; `None` is the one that runs the games.
    pub gpu: Option<GpuChoice>,
}

impl CodecCheck {
    /// The command line that starts it.
    ///
    /// # Errors
    ///
    /// When the card cannot be written as JSON.
    pub fn args(&self) -> serde_json::Result<Vec<String>> {
        let mut args = vec![ARG.to_owned(), word(self.codec).to_owned()];
        if let Some(gpu) = &self.gpu {
            args.push(serde_json::to_string(gpu)?);
        }
        Ok(args)
    }

    /// The check a command line starts; `None` for any other start, and for a codec or a card
    /// this build cannot read.
    pub fn of_args(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        args.find(|arg| arg == ARG)?;
        let codec = of_word(args.next()?.to_str()?)?;
        let gpu = match args.next() {
            Some(gpu) => Some(serde_json::from_str(gpu.to_str()?).ok()?),
            None => None,
        };
        Some(Self { codec, gpu })
    }
}

/// What a codec does on this graphics card, as tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecVerdict {
    /// It recorded the test picture and played it back.
    Works,
    /// The graphics card does not offer it: nothing is wrong.
    Missing,
    /// The card offers it, but recording it failed.
    RecordingFailed,
    /// It recorded, but the recording does not play back as it was.
    PlaybackFailed,
}

impl CodecVerdict {
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Works => 0,
            Self::Missing => 10,
            Self::RecordingFailed => 11,
            Self::PlaybackFailed => 12,
        }
    }

    /// The verdict of a check that ended with `code`, `None` when it was ended from outside.
    pub fn of_exit(code: Option<i32>) -> Self {
        [Self::Works, Self::Missing, Self::PlaybackFailed]
            .into_iter()
            .find(|verdict| code == Some(i32::from(verdict.exit_code())))
            .unwrap_or(Self::RecordingFailed)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verdict_comes_back_from_its_exit_code_and_a_died_check_is_a_failed_recording() {
        use CodecVerdict::{Missing, PlaybackFailed, RecordingFailed, Works};
        for verdict in [Works, Missing, RecordingFailed, PlaybackFailed] {
            assert_eq!(CodecVerdict::of_exit(Some(verdict.exit_code().into())), verdict);
        }
        // An access violation, a panic, a kill after the time ran out.
        for died in [Some(-1_073_741_819), Some(101), Some(1), None] {
            assert_eq!(CodecVerdict::of_exit(died), RecordingFailed, "{died:?}");
        }
    }

    fn read(args: &[&str]) -> Option<CodecCheck> {
        CodecCheck::of_args(args.iter().map(OsString::from))
    }

    #[test]
    fn a_check_comes_back_from_its_command_line_with_its_card() {
        let named = GpuChoice { name: Some("NVIDIA \"GTX\" 1660 Super".to_owned()), luid: 9 };
        for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
            for gpu in [None, Some(named.clone()), Some(GpuChoice { name: None, luid: 7 })] {
                let check = CodecCheck { codec, gpu };
                let args = check.args().unwrap();
                assert_eq!(CodecCheck::of_args(args.iter().map(OsString::from)), Some(check));
            }
        }
    }

    #[test]
    fn only_a_start_with_the_argument_and_a_known_codec_is_a_check() {
        for other in [&["--check-codec"][..], &["--check-codec", "vp9"], &["hevc"], &[]] {
            assert_eq!(read(other), None, "{other:?}");
        }
        assert_eq!(read(&["--check-codec", "hevc", "{"]), None, "never another card instead");
    }
}
