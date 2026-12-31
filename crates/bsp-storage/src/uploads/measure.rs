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
//! (`super::gates`). It comes before the sweep and the clips and runs alone. It has [`CONNECTIONS`] lanes of
//! its own: more parts at once than a home line confirms in the time of the test would rate it by a guess,
//! and take more of the space a service sells. One that failed is tried again after [`RETRY`]; one a gate
//! stopped, with the next open gates.
//!
//! # The page
//! The storage shows the measurement's life: `Measuring::shown` turns the running job's step
//! (`bsp_cloud::measure::Steps`), its time left and the upload's rate so far, or what holds an
//! asked measurement back, into the contract's [`Speed`]. It counts the asks and the measurements
//! that ended well, so a page knows that its click was taken and when a result is new; a
//! measurement that failed keeps its words until the next one starts or ends well.
//!
//! # The result
//! goes into the limits the control thread works with (`bsp_cloud::measure::apply`: the quiet-line
//! threshold unless the user set it by hand; never the rate limit), and the place keeps it
//! (`crate::copies::Desk::measured`).

use std::sync::Arc;

use backspin_contract::storage::{Speed, SpeedTest};
use bsp_cloud::LineCounters;
use bsp_cloud::measure::{self, At, MeasureError, Probe, Step};
use bsp_cloud::settings::{LineMeasurement, NetworkLimits};
use bsp_cloud::target::Target;
use bsp_cloud::transfer::{CONNECTIONS, Lanes};
use bsp_i18n::{Kept, Text, kept, text};
use bsp_model::time::{Clock, TimeSpan, Timestamp};

use super::jobs::{Row, Seat, What};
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
    /// Why the last measurement failed (module doc, The page).
    failed: Option<Kept>,
    /// The asks taken so far.
    asks: u32,
    /// The measurements that ended with a result.
    done: u32,
}

impl Measuring {
    /// Measures again; also ends the wait after a failure.
    pub fn ask(&mut self) {
        self.asked = true;
        self.not_before = None;
        self.failed = None;
        self.asks += 1;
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
                self.failed = Some(error.words());
                return Err(error);
            }
        };
        self.asked = false;
        self.not_before = None;
        self.failed = None;
        self.done += 1;
        measure::apply(limits, found);
        Ok(())
    }

    /// The measuring now (module doc, The page): the measurement in `row`, or what holds an asked
    /// one back: the job that runs first, else `why`.
    pub fn page(&self, row: &Row, why: Option<String>, now: Timestamp) -> Speed {
        let held = ahead(row).or_else(|| why.map(SpeedTest::Held));
        let job = row.jobs().iter().find(|job| job.what() == What::Measure && !job.is_stopping());
        let job = job.map(|job| (job.steps().now(), job.progress().sent()));
        self.shown(job, held, now)
    }

    /// [`Self::page`], where `job` is the running measurement's step and the bytes it handed the
    /// target so far.
    fn shown(&self, job: Option<(At, u64)>, held: Option<SpeedTest>, now: Timestamp) -> Speed {
        let test = match job {
            Some((at, sent)) => Some(running(at, sent, now)),
            None => self.asked.then(|| held.unwrap_or(SpeedTest::Starting)),
        };
        let failed = self.failed.as_ref().filter(|_| test.is_none());
        let failed = failed.map(Kept::said).unwrap_or_default();
        Speed { found: None, test, failed, asks: self.asks, done: self.done }
    }
}

/// The jobs of `row` an asked measurement waits for.
fn ahead(row: &Row) -> Option<SpeedTest> {
    Some(match row.jobs() {
        [] => return None,
        [alone] if alone.is_alone() => SpeedTest::AfterCleanup,
        jobs => SpeedTest::AfterClips(u32::try_from(jobs.len()).unwrap_or(u32::MAX)),
    })
}

/// The step `at` of a running measurement at `now`, with its whole seconds left and, while the
/// upload runs, its rate over the bytes handed since its start (from a second on, so the first
/// bytes in the socket's buffer do not read as the line).
fn running(at: At, sent: u64, now: Timestamp) -> SpeedTest {
    let took = now.since(at.since);
    match at.step {
        Step::Starting => SpeedTest::Starting,
        Step::Uploading => {
            let rate = (took >= TimeSpan::from_secs(1))
                .then(|| measure::rate_of(sent.saturating_sub(at.sent), took))
                .flatten();
            let left = at.step.length().map_or(0, |length| whole_secs(length - took));
            SpeedTest::Uploading { left, rate: rate.map(|rate| u64::from(rate.as_bps())) }
        }
    }
}

/// `span` in whole seconds, rounded up, none below nothing: "1 s left" until it is over.
fn whole_secs(span: TimeSpan) -> u32 {
    let millis = u64::try_from(span.as_millis()).unwrap_or(0);
    u32::try_from(millis.div_ceil(1000)).unwrap_or(u32::MAX)
}

/// What the worker measures with.
pub struct Tools<'a> {
    pub target: &'a dyn Target,
    /// Where the target is, for the interface's counters, as the quiet-line watch finds it
    /// (`super::line`).
    pub address: &'a Address,
    pub clock: &'a dyn Clock,
    pub seat: &'a Seat,
    /// The target sells space (`Probe::one_part_each`).
    pub one_part_each: bool,
}

/// Measures the line on the worker thread.
pub fn run(tools: &Tools<'_>) -> Result<LineMeasurement, MeasureError> {
    let seat = tools.seat;
    let places = Arc::clone(&seat.lanes);
    let lanes = Lanes::new(CONNECTIONS).entering(move || places.entered());
    let probe = Probe {
        target: tools.target,
        clock: tools.clock,
        wait: &*seat.stop,
        progress: &seat.progress,
        steps: &seat.steps,
        lanes: &lanes,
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

    /// The page's view (module doc, The page): an ask is counted and waits with its reason or
    /// starts; a running job reads as its step with the whole seconds left and, from the
    /// upload's first second on, its rate; a failure stays until the next ask; a result is
    /// counted.
    #[test]
    fn the_page_sees_each_ask_step_failure_and_result() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        assert_eq!(measuring.shown(None, None, NOW), Speed::default(), "nothing to show");
        measuring.ask();
        let game = SpeedTest::Held("A game is running.".to_owned());
        let waits = measuring.shown(None, Some(game.clone()), NOW);
        assert_eq!((waits.asks, waits.test), (1, Some(game)));
        let taken = measuring.shown(None, None, NOW).test;
        assert_eq!(taken, Some(SpeedTest::Starting), "taken, no job yet");

        let ms = TimeSpan::from_millis;
        let upload = At { step: Step::Uploading, since: NOW, sent: 1_000 };
        let test =
            |millis, sent| measuring.shown(Some((upload, sent)), None, NOW + ms(millis)).test;
        let soon = Some(SpeedTest::Uploading { left: 8, rate: None });
        assert_eq!(test(500, 9_000_000), soon, "7.5 s left reads as 8; no rate before a second");
        let rate = Some(84_000_000);
        assert_eq!(test(2_000, 21_001_000), Some(SpeedTest::Uploading { left: 6, rate }));
        let over = test(9_000, 30_001_000);
        assert!(matches!(over, Some(SpeedTest::Uploading { left: 0, .. })), "never below nothing");

        let refused = MeasureError::Line("Could not reach the bucket.".into());
        assert!(measuring.ended(Err(refused), &mut limits, NOW).is_err());
        let failed = measuring.shown(None, None, NOW);
        assert_eq!((failed.test, &*failed.failed), (None, "Could not reach the bucket."));
        measuring.ask();
        let again = measuring.shown(None, None, NOW);
        assert_eq!((again.asks, &*again.failed), (2, ""), "asked again: the failure is acted on");
        measuring.ended(Ok(found(3)), &mut limits, NOW).unwrap();
        let done = measuring.shown(None, None, NOW);
        assert_eq!((done.test, done.done, &*done.failed), (None, 1, ""));
    }
}
