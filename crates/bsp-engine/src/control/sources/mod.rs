//! What hears the running games beside their pictures, on the control thread. Each of these sources
//! has a thread per game that asks or reads; here is what starts and ends those threads with the
//! runs ([`follow`]) and what their updates do to the run of their game.
//!
//! - [`push`]: what the games post to the recorder.
//! - [`polls`]: the local interfaces a game answers on.
//! - [`stats`]: the files a game writes after each run.
//! - [`log_tail`]: the log a game writes for itself, whose facts are the runs' match facts.
//! - [`report`]: what a game's publisher states of a finished match, and the clips cut from it.
//! - [`integrations`]: the status of every source, those that arrive elsewhere too: the poll
//!   sources (`crate::poll`), the push integrations (`super::settings`, `crate::gsi`) and the
//!   screen rules (`crate::detect`).

pub(super) mod integrations;
pub(super) mod log_tail;
pub(super) mod polls;
pub(super) mod push;
pub(super) mod report;
pub(super) mod stats;

#[cfg(test)]
mod log_tail_tests;
#[cfg(test)]
pub(super) mod stats_tests;

use super::Control;

/// Starts and ends the sources' threads as the runs and the settings are now: the poll sources,
/// the stats files and the logs. A report's fetch starts when its match ends ([`report::tick`]).
pub(super) fn follow(control: &mut Control) {
    polls::follow(control);
    stats::follow(control);
    log_tail::follow(control);
}
