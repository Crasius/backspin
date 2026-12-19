//! The crate's one error type. Container bytes, codec bytes and decoder status codes are data
//! from outside the process (RS-DONT-04): every malformed, truncated or unsupported input ends in
//! a variant here, never in a panic. Messages are `&'static str` so that building an error on a
//! hot path allocates nothing; I/O errors keep the path, because the app shows them with an
//! "Open folder" action (rule `ui`, Messages and states).

use std::io;
use std::path::PathBuf;

pub type Result<T, E = MediaError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("{action} {path}: {source}")]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// The data ends inside a structure (a box, an OBU, a descriptor).
    #[error("truncated {0}")]
    Truncated(&'static str),
    /// The data contradicts its own format.
    #[error("malformed {0}")]
    Malformed(&'static str),
    /// Valid data this crate does not handle (another codec, an edit list shape we never write).
    #[error("unsupported {0}")]
    Unsupported(&'static str),
    /// The caller broke a documented precondition (no tracks, non-increasing timestamps).
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
    /// A size or count above the limits this crate sets against hostile files.
    #[error("too large: {0}")]
    TooLarge(&'static str),
    /// The file has no video track, but the operation needs one.
    #[error("the file has no video track")]
    NoVideo,
    /// The caller's video decoder ([`crate::StillDecoder`]) failed, or its output did not hold
    /// the frame asked for; `code` is the decoder's own status, 0 where it has none. The GPU's
    /// decoder keeps its own error beside this one (`bsp_decode::stills`).
    #[error("video decoder: {stage} failed ({code})")]
    VideoDecoder { stage: &'static str, code: i32 },
    /// symphonia's AAC decoder rejected a packet or the configuration.
    #[error("AAC decoder: {0}")]
    AudioDecoder(String),
}

impl MediaError {
    pub(crate) fn io(action: &'static str, path: &std::path::Path, source: io::Error) -> Self {
        Self::Io { action, path: path.to_path_buf(), source }
    }
}
