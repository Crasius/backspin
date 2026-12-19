//! Where a running measurement stands, for the user's eyes. The measurement's thread writes its
//! step when it enters one ([`Steps::enter`]); the thread that shows it reads the step, when it
//! began and how many bytes the upload had handed the target by then ([`Steps::now`]), and works
//! out the time left ([`Step::length`]) and the upload's rate so far from them.
//!
//! One lock around three numbers, taken three times per test by the writer and once a
//! round by the reader: no torn reading of a step with another step's start, and nothing on a
//! hot path.

use std::sync::{Mutex, PoisonError};

use bsp_model::time::{TimeSpan, Timestamp};

use super::run::{DOWNLOAD_FOR, UPLOAD_FOR};

/// A step of a measurement (`super::run`, module doc, The steps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Before the upload: an unfinished upload of an earlier test is cleared.
    #[default]
    Starting,
    /// Made-up bytes go up.
    Uploading,
    /// A verified copy is read back.
    Reading,
}

impl Step {
    /// How long the step runs at most; `None` for the short clearing before the upload.
    pub const fn length(self) -> Option<TimeSpan> {
        match self {
            Self::Starting => None,
            Self::Uploading => Some(UPLOAD_FOR),
            Self::Reading => Some(DOWNLOAD_FOR),
        }
    }
}

/// A step, when it began and `Progress::sent` then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct At {
    pub step: Step,
    pub since: Timestamp,
    /// The bytes the measurement had handed the target when the step began.
    pub sent: u64,
}

/// Where a running measurement stands (module doc).
#[derive(Debug, Default)]
pub struct Steps {
    at: Mutex<At>,
}

impl Steps {
    pub fn new() -> Self {
        Self::default()
    }

    /// The measurement enters `step` at `since`, having handed the target `sent` bytes.
    pub fn enter(&self, step: Step, since: Timestamp, sent: u64) {
        *self.at.lock().unwrap_or_else(PoisonError::into_inner) = At { step, since, sent };
    }

    /// The step the measurement is in.
    pub fn now(&self) -> At {
        *self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
