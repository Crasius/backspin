//! When the speed test runs, and what becomes of its result (`docs/architecture.md`, Cloud,
//! Measuring the line). The test itself is `bsp_cloud::measure`'s: the upload rate to the place
//! and nothing else.
//!
//! # When ([`Measuring::is_wanted`])
//! - **At setup**: the limits hold no measurement. The place's own gate has asked for a passing
//!   test before, so this is the first round after one.
//! - **The storage asks** ([`Measuring::ask`]).
//! - **Another interface**: the quiet-line watch read its last sample on another interface
//!   than the measurement's. The watch samples only while something is due, so a moved route
//!   is noticed with the next clip, not before.
//!
//! A measurement is a job like a clip: it waits for the gates, the game's first, and stops
//! with them; it does not wait for the quiet line, whose threshold it finds
//! (`super::gates`). It comes before the sweep and the clips and runs alone, on every
//! lane the uploads use (`super::jobs`, Side by side), so it rates what the uploads can
//! reach. One that failed is tried again after [`RETRY`]; one a gate stopped, with the next
//! open gates.
//!
//! # The result
//! goes into the limits the control thread works with (`bsp_cloud::measure::apply`: the quiet-line
//! threshold unless the user set it by hand; never the rate limit), and the place keeps it
//! (`crate::copies::Desk::measured`).

use bsp_cloud::LineCounters;
use bsp_cloud::measure::{self, MeasureError, Probe};
use bsp_cloud::settings::{LineMeasurement, NetworkLimits};
use bsp_cloud::target::Target;
use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::jobs::Seat;
use super::line::Address;

/// A measurement that failed is tried again after this (our own).
pub const RETRY: TimeSpan = TimeSpan::from_secs(10 * 60);
/// What the status says while a measurement runs.
pub const MEASURING: Text = text!("speed.measuring");

/// A measurement that failed, as the storage's last problem.
pub fn problem(error: &MeasureError) -> Kept {
    kept!("speed.problem", error = error.words())
}

/// The control thread's memory of the measuring (module doc).
#[derive(Debug, Default)]
pub struct Measuring {
    /// The storage asked to measure again.
    asked: bool,
    /// After a failure: not before this.
    not_before: Option<Timestamp>,
}

impl Measuring {
    /// Measures again; also ends the wait after a failure.
    pub fn ask(&mut self) {
        self.asked = true;
        self.not_before = None;
    }

    /// Whether a measurement is due at `now` (module doc, When). `interface` is the one the
    /// quiet-line watch last sampled.
    pub fn is_wanted(
        &self,
        limits: &NetworkLimits,
        interface: Option<u64>,
        now: Timestamp,
    ) -> bool {
        if self.not_before.is_some_and(|at| now < at) {
            return false;
        }
        let Some(measured) = limits.measured else { return true };
        self.asked || interface.is_some_and(|interface| interface != measured.interface)
    }

    /// The measurement ended: the result goes into `limits`; a failure comes back in the user's
    /// words. A stop changes nothing, so the measurement starts again with the gates.
    pub fn ended(
        &mut self,
        result: Result<LineMeasurement, MeasureError>,
        limits: &mut NetworkLimits,
        now: Timestamp,
    ) -> Result<(), MeasureError> {
        let found = match result {
            Ok(found) => found,
            Err(MeasureError::Stopped) => return Ok(()),
            Err(error) => {
                self.asked = false;
                self.not_before = Some(now + RETRY);
                return Err(error);
            }
        };
        self.asked = false;
        self.not_before = None;
        measure::apply(limits, found);
        Ok(())
    }
}

/// What the worker measures with.
pub struct Tools<'a> {
    pub target: &'a dyn Target,
    /// Where the target is, for the interface's counters, as the quiet-line watch finds it
    /// (`super::line`).
    pub address: &'a Address,
    pub clock: &'a dyn Clock,
    /// The job's place in the row: the speed test runs on all of its lanes.
    pub seat: &'a Seat,
    /// The target sells space (`Probe::one_part_each`).
    pub one_part_each: bool,
}

/// Measures the line on the worker thread.
pub fn run(tools: &Tools<'_>) -> Result<LineMeasurement, MeasureError> {
    let seat = tools.seat;
    let probe = Probe {
        target: tools.target,
        clock: tools.clock,
        wait: &*seat.stop,
        progress: &seat.progress,
        lanes: &seat.lanes,
        one_part_each: tools.one_part_each,
    };
    let mut counters = LineCounters::to(tools.address.resolve()?);
    measure::measure_line(&probe, &mut counters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bsp_model::time::WallTime;
    use bsp_model::units::Bitrate;

    const NOW: Timestamp = Timestamp::from_hns(10_000_000_000);
    const CABLE: u64 = 7;

    fn found(at: i64) -> LineMeasurement {
        LineMeasurement {
            at: WallTime::from_unix_millis(at),
            interface: CABLE,
            upload: Bitrate::from_mbps(50),
        }
    }

    #[test]
    fn the_line_is_measured_at_setup_when_asked_and_on_another_interface() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        let wanted =
            |m: &Measuring, limits: &NetworkLimits, interface| m.is_wanted(limits, interface, NOW);
        assert!(wanted(&measuring, &limits, None), "at setup");

        measuring.ended(Ok(found(1)), &mut limits, NOW).unwrap();
        assert_eq!(limits.measured, Some(found(1)));
        assert!(!wanted(&measuring, &limits, None), "measured");
        assert!(!wanted(&measuring, &limits, Some(CABLE)), "the same line");
        assert!(wanted(&measuring, &limits, Some(CABLE + 1)), "the route moved to another adapter");

        measuring.ask();
        assert!(wanted(&measuring, &limits, Some(CABLE)));
        // A game stopped it: still wanted, at once.
        measuring.ended(Err(MeasureError::Stopped), &mut limits, NOW).unwrap();
        assert!(wanted(&measuring, &limits, Some(CABLE)));
        measuring.ended(Ok(found(2)), &mut limits, NOW).unwrap();
        assert!(!wanted(&measuring, &limits, Some(CABLE)), "asked once");
    }

    #[test]
    fn a_failed_measurement_waits_before_it_is_tried_again() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        let failed = MeasureError::Line("The counters cannot be read.".into());
        assert_eq!(measuring.ended(Err(failed.clone()), &mut limits, NOW), Err(failed));
        assert_eq!(limits, NetworkLimits::default(), "nothing changed");
        let soon = NOW + RETRY - TimeSpan::from_secs(1);
        assert!(!measuring.is_wanted(&limits, None, soon));
        assert!(measuring.is_wanted(&limits, None, NOW + RETRY));
        measuring.ask();
        assert!(measuring.is_wanted(&limits, None, soon), "asked");
    }
}
