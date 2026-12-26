//! The speed test (`docs/architecture.md`, Cloud, Measuring the line): how fast the target takes an
//! upload, and, as a job of its own, how fast a copy comes back. The upload runs on as many
//! connections at once as the uploads use, so its rate is what the uploads can reach, not one
//! connection's (one connection carried 121 Mbit/s on a line ten times as fast). It still sets no
//! rate limit, which is the user's alone, and it stands for the line's speed in the busy level
//! until the user types the line's own (`crate::settings`, Busy). It watches no other traffic: the
//! quiet-line gate does that live while it decides.
//!
//! # The pure part
//! [`apply`] records a test in the limits and sets the busy level from the line's speed
//! (`NetworkLimits::busy_level`); the rate limit is never touched. The uploader applies its
//! test to the limits it works with, and the app writes the same into the settings; applying
//! twice changes nothing.
//!
//! # The run
//! `run` holds the test itself ([`measure_line`], [`measure_download`]) against the target
//! contract, with the counters, the clock and the wait handed in, so the tests run it on a
//! target in memory. Every number in it is our own. It says which step it is in through the
//! probe's [`Steps`] (`steps`), so the settings page can show the step, its time left and the
//! upload's rate while the test runs.
//!
//! # What it cannot see
//! The line beyond the target: a bucket that takes less than the line gives is rated as the
//! line.

mod run;
mod steps;

use crate::settings::{LineMeasurement, NetworkLimits};
use std::fmt;

use bsp_i18n::{Kept, kept};
use bsp_model::time::TimeSpan;
use bsp_model::units::Bitrate;

use crate::target::TargetError;

pub use run::{
    Counters, DOWNLOAD_BLOCK, DOWNLOAD_FOR, DOWNLOAD_MAX, KnownCopy, OBJECT, PART, Probe,
    UPLOAD_FOR, UPLOAD_MAX, clear_leftovers, measure_download, measure_line,
};
pub use steps::{At, Step, Steps};

/// Why a measurement gave no result.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MeasureError {
    /// A gate closed (a game, a pause); whatever the upload left at the target is aborted
    /// before the next measurement and by the sweep ([`clear_leftovers`]).
    Stopped,
    /// The interface's counters could not be read, or nothing moved.
    Line(Kept),
    Target(#[from] TargetError),
}

impl MeasureError {
    /// Why, for the user.
    pub fn words(&self) -> Kept {
        match self {
            Self::Stopped => kept!("measure.stopped"),
            Self::Line(why) => why.clone(),
            Self::Target(error) => error.what.clone(),
        }
    }
}

impl fmt::Display for MeasureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.words().source())
    }
}

/// `bytes` over `span` as a rate; `None` for no time at all. A rate past what a [`Bitrate`]
/// holds (4.29 Gbit/s) is that most.
pub fn rate_of(bytes: u64, span: TimeSpan) -> Option<Bitrate> {
    let hns = u128::try_from(span.as_hns()).ok().filter(|hns| *hns > 0)?;
    let bps = u128::from(bytes) * 8 * 10_000_000 / hns;
    Some(Bitrate::from_bps(u32::try_from(bps).unwrap_or(u32::MAX)))
}

/// Records `measured` in `limits` and sets the busy level from the line's speed (module doc).
pub fn apply(limits: &mut NetworkLimits, measured: LineMeasurement) {
    limits.measured = Some(measured);
    limits.quiet_line = limits.busy_level();
}

#[cfg(test)]
#[path = "speed_test_tests.rs"]
mod tests;
