//! One session's depth recording on the `bsp-analog` thread: its counters, the line they
//! become, and whether the keyboard was found silent.

use std::fmt;
use std::time::Duration;

use bsp_input::LogStats;
use bsp_input::analog::SILENT_PRESSES;
use bsp_model::time::{TimeSpan, Timestamp};

use crate::input::{DRAIN_PERIOD, GAP_BUCKETS, gap_bucket, write_cpu, write_gaps};

/// A running session's counters.
pub(super) struct Session {
    started: Timestamp,
    /// The thread's CPU time and the log's counters when the session started.
    cpu: Duration,
    stats: LogStats,
    /// The product name of the keyboard that was opened, the last one of the session.
    keyboard: Option<String>,
    reports: u64,
    depth_reports: u64,
    losses: u64,
    last_report: Option<Timestamp>,
    gaps: [u64; GAP_BUCKETS],
    reads: u64,
    largest: u64,
}

impl Session {
    pub(super) const fn start(at: Timestamp, cpu: Duration, stats: LogStats) -> Self {
        Self {
            started: at,
            cpu,
            stats,
            keyboard: None,
            reports: 0,
            depth_reports: 0,
            losses: 0,
            last_report: None,
            gaps: [0; GAP_BUCKETS],
            reads: 0,
            largest: 0,
        }
    }

    /// One wait brought `reports` reports.
    pub(super) fn read(&mut self, reports: usize) {
        self.reads += 1;
        self.largest = self.largest.max(u64::try_from(reports).unwrap_or(u64::MAX));
    }

    /// A keyboard was opened.
    pub(super) fn opened(&mut self, name: String) {
        self.keyboard = Some(name);
        self.last_report = None;
    }

    /// One input report at `at`; `depth` when it carried the press depth.
    pub(super) fn count(&mut self, at: Timestamp, depth: bool) {
        self.reports += 1;
        self.depth_reports += u64::from(depth);
        if let Some(last) = self.last_report.replace(at)
            && let Some(count) = self.gaps.get_mut(gap_bucket(last, at))
        {
            *count += 1;
        }
    }

    /// The keyboard was lost to a read error.
    pub(super) fn lost(&mut self) {
        self.losses += 1;
        self.last_report = None;
    }

    /// Whether the keyboard that is still open at the session's end was silent: the depth is
    /// not live at the end (`live`: no report ever came, or the log's rule found the board
    /// silent after its first one) although the user pressed keys of the capture set. The
    /// presses are an estimate from the log's counters: its key samples of the session less
    /// the typing guard's two marks per trip, halved, since a stored press has its release.
    /// `stats` are the log's counters now.
    pub(super) fn found_silent(&self, live: bool, stats: &LogStats) -> bool {
        let samples = stats.key_samples.saturating_sub(self.stats.key_samples);
        let trips = stats.guard_trips.saturating_sub(self.stats.guard_trips);
        let presses = samples.saturating_sub(trips.saturating_mul(2)) / 2;
        !live && presses >= u64::from(SILENT_PRESSES)
    }

    pub(super) fn end(self, at: Timestamp, cpu: Duration, stats: &LogStats) -> DepthSummary {
        DepthSummary {
            span: at.since(self.started),
            keyboard: self.keyboard,
            reports: self.reports,
            depth_reports: self.depth_reports,
            losses: self.losses,
            gaps: self.gaps,
            reads: self.reads,
            largest: self.largest,
            depth_samples: stats.depth_samples.saturating_sub(self.stats.depth_samples),
            depth_lost_early: stats.depth_lost_early.saturating_sub(self.stats.depth_lost_early),
            cpu: cpu.saturating_sub(self.cpu),
        }
    }
}

/// What one session's depth recording cost and kept; the `bsp-analog` thread writes it to the
/// log file as one line. It holds counts, times and the keyboard's product name, never a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepthSummary {
    /// How long the session recorded the press depth.
    pub span: TimeSpan,
    /// The keyboard that was read; `None` when none was opened.
    pub keyboard: Option<String>,
    /// Input reports read, whatever the gate did with them.
    pub reports: u64,
    /// Those that carried the press depth.
    pub depth_reports: u64,
    /// Read errors: how often the keyboard was lost.
    pub losses: u64,
    /// The gaps between the stamps of two reports in a row, by `crate::input::GAP_BOUNDS_US`.
    pub gaps: [u64; GAP_BUCKETS],
    /// The waits that brought reports: the thread's wake-ups for the keyboard.
    pub reads: u64,
    /// The most reports one wait brought.
    pub largest: u64,
    /// Depth samples the log took during the session, the live marks included.
    pub depth_samples: u64,
    /// Depth samples that gave way while younger than the log's span.
    pub depth_lost_early: u64,
    /// The CPU time the `bsp-analog` thread used during the session.
    pub cpu: Duration,
}

impl fmt::Display for DepthSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let millis = self.span.as_millis();
        write!(
            f,
            "{}.{} s: {}, {} reports, {} with depth, {} depth samples, {} depth samples lost \
             early, {} read errors; gaps between reports in µs:",
            millis / 1000,
            millis % 1000 / 100,
            self.keyboard.as_deref().unwrap_or("no keyboard read"),
            self.reports,
            self.depth_reports,
            self.depth_samples,
            self.depth_lost_early,
            self.losses,
        )?;
        write_gaps(f, &self.gaps)?;
        write!(
            f,
            "; read every {} ms while reports came: {} reads, {} reports in the largest; ",
            DRAIN_PERIOD.as_millis(),
            self.reads,
            self.largest,
        )?;
        write_cpu(f, "bsp-analog", self.cpu, self.span)
    }
}
