//! The status of a runtime call and the ways a runtime fails to load, the same for AMF and
//! oneVPL. The runtimes do not know who loads them, so an error names no backend; the encoder
//! and the decoder each add theirs (`bsp_encode::EncodeError`).

use std::fmt;

/// A status code of a backend's runtime and the name its header gives it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BackendStatus {
    /// The code as the runtime returned it, widened: the runtimes' codes are 32-bit, signed or
    /// not.
    pub code: i64,
    /// The header's name ("`NV_ENC_ERR_INVALID_PARAM`"); a code newer than the header reads as
    /// the backend's unknown name.
    pub name: &'static str,
}

impl fmt::Display for BackendStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name, self.code)
    }
}

impl fmt::Debug for BackendStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Why a runtime could not be loaded or started.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    /// The runtime's library is not there or did not load (no driver of the vendor).
    #[error("the runtime is missing: {detail}")]
    Missing { detail: String },
    #[error("the runtime has no entry point {name}")]
    EntryPointMissing { name: &'static str },
    /// The runtime refused the vendored headers' version.
    #[error("the runtime is too old ({detail})")]
    TooOld { detail: String },
    /// A runtime call made while loading failed.
    #[error("{call} failed with {status}: {detail}")]
    Call { call: &'static str, status: BackendStatus, detail: String },
    #[error("{call} failed: {detail}")]
    Win32 { call: &'static str, detail: String },
}
