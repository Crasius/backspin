//! The messages between the app and a codec check: the recorder's binary started with
//! [`CODEC_CHECK_ARG`] and a codec's word ([`codec_word`]), one process per codec. It encodes a
//! short test picture with the graphics card, plays it back and ends.
//!
//! A driver can claim a codec and still fail it, so what the driver says is not enough. One that
//! crashes or hangs in the check takes that codec's process with it and nothing else.
//!
//! The answer is the exit code ([`CodecVerdict`]); any other code is a check that died, which is a
//! codec that does not record. Standard output has the reason in the worker's words, for the log.

use bsp_model::clip::VideoCodec;

/// The argument that makes the recorder's binary a codec check; the codec's word follows it.
pub const CODEC_CHECK_ARG: &str = "--check-codec";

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
pub const fn codec_word(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::Av1 => "av1",
        VideoCodec::Hevc => "hevc",
        VideoCodec::H264 => "h264",
    }
}

/// The codec of a command line's `word`.
pub fn codec_of_word(word: &str) -> Option<VideoCodec> {
    [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264]
        .into_iter()
        .find(|codec| codec_word(*codec) == word)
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

    #[test]
    fn a_codec_comes_back_from_its_word() {
        for codec in [VideoCodec::Av1, VideoCodec::Hevc, VideoCodec::H264] {
            assert_eq!(codec_of_word(codec_word(codec)), Some(codec));
        }
        assert_eq!(codec_of_word("vp9"), None);
    }
}
