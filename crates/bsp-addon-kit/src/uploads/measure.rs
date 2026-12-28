//! When the speed test runs, and what becomes of its result (`docs/architecture.md`, Cloud,
//! Measuring the line). The test itself is `bsp_cloud::measure`'s: the upload rate to the place
//! and nothing else.
//!
//! # When ([`Measuring::wanted`])
//! - **At setup**: the limits hold no measurement. The module gate has asked for a passing
//!   connection test before, so this is the first round after one.
//! - **"Test speed"** on the page ([`Measuring::ask`]).
//! - **Another interface**: the quiet-line watch read its last sample on another interface
//!   than the measurement's. The watch samples only while something is due, so a moved route
//!   is noticed with the next clip, not before.
//! - **The download rate alone**, for an add-on that asks for it: a measurement without one, once a verified copy is known;
//!   one try per copy that came since, so a copy that cannot be read is not asked for ever.
//!   A new speed test on the same interface keeps the download rate there was, so the read-back
//!   runs once per interface, not after every test.
//!
//! A measurement is a job like a clip: it waits for the gates, the game's first, and stops
//! with them; it does not wait for the quiet line, whose threshold it finds
//! (`super::gates`). It comes before the sweep and the clips and runs alone, on every
//! lane the uploads use (`super::jobs`, Side by side), so it rates what the uploads can
//! reach. One that failed is tried again after [`RETRY`]; one a gate stopped, with the next
//! open gates.
//!
//! # The page
//! The settings page shows the measurement's life (`crate::view::speed`): `Measuring::shown`
//! turns the running job's step (`bsp_cloud::measure::Steps`), its time left and the upload's
//! rate so far, or what holds an asked measurement back, into the page's
//! [`Speed`]. It counts the user's asks and the measurements that ended well, so
//! the page knows that its click was taken and when a result is new; a whole measurement that
//! failed keeps its words until the next one starts or ends well.
//!
//! # The result
//! The control thread applies it to the limits it works with (`bsp_cloud::measure::apply`: the
//! quiet-line threshold unless the user set it by hand; never the rate limit) and saves it. Until
//! the settings hold it the result lives in this process: [`Measuring::merge`] puts it back over
//! settings that were read again and lack it.

use bsp_cloud::LineCounters;
use bsp_cloud::measure::{self, At, KnownCopy, MeasureError, Probe, Step};
use bsp_cloud::settings::{LineMeasurement, NetworkLimits};
use bsp_cloud::target::Target;
use bsp_i18n::{Kept, Text, kept, language, t, text};
use bsp_model::time::{Clock, TimeSpan, Timestamp, WallTime, utc_offset_minutes};
use bsp_model::units::Bitrate;

use super::jobs::{Row, Seat, What};
use super::line::Address;

const DAY_MS: i64 = 86_400_000;

/// A measurement that failed is tried again after this (our own).
pub const RETRY: TimeSpan = TimeSpan::from_secs(10 * 60);
/// What the status says while a measurement runs.
pub const MEASURING: Text = text!("speed.measuring");

/// A measurement that failed, as the page's last problem.
pub fn problem(error: &MeasureError) -> Kept {
    kept!("speed.problem", error = error.words())
}

/// The measurement a round wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// The whole measurement.
    Line,
    /// The download rate, into the measurement there is.
    Download,
}

/// What a measurement job found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Line(LineMeasurement),
    Download(Bitrate),
}

/// The place in the words of the Network card. In a language with cases each stands in one: in
/// German all three carry their preposition ("zu deinem Bucket", "aus deinem Bucket", "im
/// Bucket").
#[derive(Clone, Copy, Debug)]
pub struct PlaceWords {
    /// "121 Mbit/s to your bucket".
    pub to: Text,
    /// "Reading a clip back from your bucket".
    pub from: Text,
    /// "the cleanup at the bucket".
    pub at: Text,
    /// Under the line's speed while it is the speed test's: that the user's own is likely higher.
    /// It gets the share of it that must be free, in percent.
    pub tested: fn(u64) -> String,
    /// Under it once the user typed it, with the same share.
    pub typed: fn(u64) -> String,
}

/// What the page shows of the speed test (`crate::view::speed`); the control thread fills it
/// (`Measuring::shown`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speed {
    /// A test runs or waits.
    pub run: Option<Run>,
    /// Why the last test failed, while no other runs.
    pub failed: Option<String>,
    /// The user's asks the control thread took.
    pub asks: u64,
    /// The tests that ended with a result.
    pub done: u64,
    /// The start of today, in local time, for the result's day: a time that ran on would be another
    /// page every round.
    pub local_now: WallTime,
    /// Minutes to add to UTC for local time.
    pub offset_minutes: i32,
}

/// A test that runs or waits: its step and, in whole seconds, the time the step has left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// Asked, held back: what holds it, as a sentence.
    Waiting(String),
    /// Taken, before the upload.
    Starting,
    /// The rate so far, from its first second on.
    Uploading {
        left: u32,
        rate: Option<Bitrate>,
    },
    Reading {
        left: u32,
    },
}

/// The control thread's memory of the measuring (module doc).
#[derive(Debug, Default)]
pub struct Measuring {
    /// This process's own result, until the settings hold one as new.
    found: Option<LineMeasurement>,
    /// The user asked to measure again.
    asked: bool,
    /// After a failure: not before this.
    not_before: Option<Timestamp>,
    /// The download rate alone was tried and failed with the copies known so far.
    download_failed: bool,
    /// Why the last whole measurement failed, in the user's words (module doc, The page).
    failed: Option<Kept>,
    /// The user's asks taken so far.
    asks: u64,
    /// The measurements that ended with a result.
    done: u64,
}

impl Measuring {
    /// The user's "Measure again": also ends the wait after a failure.
    pub fn ask(&mut self) {
        self.asked = true;
        self.not_before = None;
        self.download_failed = false;
        self.failed = None;
        self.asks += 1;
    }

    /// A clip went up verified: there is a copy to read.
    pub fn copy_came(&mut self) {
        self.download_failed = false;
    }

    /// Puts this process's result over reloaded `limits` that do not hold one as new, and
    /// forgets it once they do.
    pub fn merge(&mut self, limits: &mut NetworkLimits) {
        let Some(found) = self.found else { return };
        if limits.measured.is_some_and(|stored| stored.at >= found.at) {
            self.found = None;
        } else {
            measure::apply(limits, found);
        }
    }

    /// Which measurement is due at `now` (module doc, When). `interface` is the one the
    /// quiet-line watch last sampled; `copy` says that a verified copy is known.
    pub fn wanted(
        &self,
        limits: &NetworkLimits,
        interface: Option<u64>,
        copy: bool,
        now: Timestamp,
    ) -> Option<Wanted> {
        if self.not_before.is_some_and(|at| now < at) {
            return None;
        }
        let Some(measured) = limits.measured else {
            return Some(Wanted::Line);
        };
        if self.asked || interface.is_some_and(|interface| interface != measured.interface) {
            return Some(Wanted::Line);
        }
        (measured.download.is_none() && copy && !self.download_failed).then_some(Wanted::Download)
    }

    /// The measurement job `wanted` ended: the result goes into `limits`; a failure comes back
    /// in the user's words. A stop changes nothing, so the measurement starts again with the
    /// gates.
    pub fn ended(
        &mut self,
        wanted: Wanted,
        result: Result<Found, MeasureError>,
        limits: &mut NetworkLimits,
        now: Timestamp,
    ) -> Result<(), MeasureError> {
        let found = match result {
            Ok(Found::Line(found)) => {
                let same = limits.measured.filter(|old| old.interface == found.interface);
                LineMeasurement { download: same.and_then(|old| old.download), ..found }
            }
            Ok(Found::Download(rate)) => match limits.measured {
                Some(measured) => LineMeasurement { download: Some(rate), ..measured },
                None => return Ok(()),
            },
            Err(MeasureError::Stopped) => return Ok(()),
            Err(error) => {
                match wanted {
                    Wanted::Line => {
                        self.asked = false;
                        self.not_before = Some(now + RETRY);
                        self.failed = Some(error.words());
                    }
                    Wanted::Download => self.download_failed = true,
                }
                return Err(error);
            }
        };
        self.asked = false;
        self.not_before = None;
        if wanted == Wanted::Line {
            self.failed = None;
            self.done += 1;
        }
        self.found = Some(found);
        measure::apply(limits, found);
        Ok(())
    }

    /// What the settings page shows of the measuring now (module doc, The page): the measurement in
    /// `row`, or what holds an asked one back: the job that runs first, else `why`.
    pub fn page(
        &self,
        (row, words): (&Row, &PlaceWords),
        why: Option<&str>,
        clock: &dyn Clock,
    ) -> Speed {
        let held = ahead(row, words).or_else(|| why.map(waits));
        let job = row.jobs().iter().find(|job| job.what() == What::Measure && !job.is_stopping());
        let job = job.map(|job| (job.steps().now(), job.progress().sent()));
        let offset_minutes = utc_offset_minutes();
        let local = clock.wall_now().with_offset_minutes(offset_minutes).as_unix_millis();
        Speed {
            local_now: WallTime::from_unix_millis(local.div_euclid(DAY_MS) * DAY_MS),
            offset_minutes,
            ..self.shown(job, held, clock.now())
        }
    }

    /// [`Self::page`] without the time of day: `job` is the running measurement's steps and the
    /// bytes it handed the target so far.
    fn shown(&self, job: Option<(At, u64)>, held: Option<String>, now: Timestamp) -> Speed {
        let run = match job {
            Some((at, sent)) => Some(running(at, sent, now)),
            None if self.asked => Some(held.map_or(Run::Starting, Run::Waiting)),
            None => None,
        };
        let failed = if run.is_some() { None } else { self.failed.as_ref().map(Kept::said) };
        Speed { run, failed, asks: self.asks, done: self.done, ..Speed::default() }
    }
}

/// The jobs of `row` an asked measurement waits for.
fn ahead(row: &Row, words: &PlaceWords) -> Option<String> {
    Some(match row.jobs() {
        [] => return None,
        [alone] if alone.is_alone() => t!("speed.after_sweep", at = words.at),
        [_] => t!("speed.after_clip").to_owned(),
        _ => t!("speed.after_clips").to_owned(),
    })
}

/// The reason `why`, a sentence of its own, as what a test waits for.
fn waits(why: &str) -> String {
    let mut chars = why.chars();
    let first = chars.next().filter(|_| !language().capital_nouns);
    let why = first.map_or(why.to_owned(), |first| first.to_lowercase().chain(chars).collect());
    t!("speed.waits", why)
}

/// The step `at` of a running measurement at `now`, with its whole seconds left and, while the
/// upload runs, its rate over the bytes handed since its start (from a second on, so the first
/// bytes in the socket's buffer do not read as the line).
fn running(at: At, sent: u64, now: Timestamp) -> Run {
    let took = now.since(at.since);
    let left = at.step.length().map_or(0, |length| whole_secs(length - took));
    match at.step {
        Step::Starting => Run::Starting,
        Step::Uploading => {
            let rate = (took >= TimeSpan::from_secs(1))
                .then(|| measure::rate_of(sent.saturating_sub(at.sent), took))
                .flatten();
            Run::Uploading { left, rate }
        }
        Step::Reading => Run::Reading { left },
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
    /// The job's place in the row: the speed test runs on all of its lanes.
    pub seat: &'a Seat,
    /// The target sells space (`Probe::one_part_each`).
    pub one_part_each: bool,
}

/// Runs the measurement `wanted` on the worker thread.
pub fn run(
    tools: &Tools<'_>,
    wanted: Wanted,
    copy: Option<&KnownCopy>,
) -> Result<Found, MeasureError> {
    let seat = tools.seat;
    let probe = Probe {
        target: tools.target,
        clock: tools.clock,
        wait: &*seat.stop,
        progress: &seat.progress,
        steps: &seat.steps,
        lanes: &seat.lanes,
        one_part_each: tools.one_part_each,
    };
    match (wanted, copy) {
        (Wanted::Line, _) => {
            let mut counters = LineCounters::to(tools.address.resolve()?);
            measure::measure_line(&probe, &mut counters).map(Found::Line)
        }
        (Wanted::Download, Some(copy)) => {
            measure::measure_download(&probe, copy).map(Found::Download)
        }
        (Wanted::Download, None) => Err(MeasureError::Line(kept!("speed.no_copy"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bsp_cloud::settings::HandSet;

    const NOW: Timestamp = Timestamp::from_hns(10_000_000_000);
    const CABLE: u64 = 7;

    fn found(at: i64, download: Option<Bitrate>) -> LineMeasurement {
        LineMeasurement {
            at: WallTime::from_unix_millis(at),
            interface: CABLE,
            upload: Bitrate::from_mbps(50),
            download,
        }
    }

    #[test]
    fn the_line_is_measured_at_setup_when_asked_and_on_another_interface() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        let wanted = |m: &Measuring, limits: &NetworkLimits, interface, copy| {
            m.wanted(limits, interface, copy, NOW)
        };
        assert_eq!(wanted(&measuring, &limits, None, false), Some(Wanted::Line), "at setup");

        measuring.ended(Wanted::Line, Ok(Found::Line(found(1, None))), &mut limits, NOW).unwrap();
        assert_eq!(wanted(&measuring, &limits, None, false), None, "measured");
        assert_eq!(wanted(&measuring, &limits, Some(CABLE), false), None, "the same line");
        let moved = wanted(&measuring, &limits, Some(CABLE + 1), false);
        assert_eq!(moved, Some(Wanted::Line), "the route moved to another adapter");

        measuring.ask();
        assert_eq!(wanted(&measuring, &limits, Some(CABLE), false), Some(Wanted::Line));
        // A game stopped it: still wanted, at once.
        measuring.ended(Wanted::Line, Err(MeasureError::Stopped), &mut limits, NOW).unwrap();
        assert_eq!(wanted(&measuring, &limits, Some(CABLE), false), Some(Wanted::Line));
        measuring.ended(Wanted::Line, Ok(Found::Line(found(2, None))), &mut limits, NOW).unwrap();
        assert_eq!(wanted(&measuring, &limits, Some(CABLE), false), None, "asked once");
    }

    #[test]
    fn the_download_rate_follows_with_the_first_verified_copy() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        measuring.ended(Wanted::Line, Ok(Found::Line(found(1, None))), &mut limits, NOW).unwrap();
        assert_eq!(measuring.wanted(&limits, Some(CABLE), false, NOW), None, "nothing to read");
        assert_eq!(measuring.wanted(&limits, Some(CABLE), true, NOW), Some(Wanted::Download));

        // The copy could not be read: not again before another copy came, or the user asks.
        let gone = MeasureError::Line("gone".into());
        assert_eq!(
            measuring.ended(Wanted::Download, Err(gone.clone()), &mut limits, NOW),
            Err(gone)
        );
        let later = NOW + RETRY;
        assert_eq!(measuring.wanted(&limits, Some(CABLE), true, later), None);
        assert_eq!(measuring.wanted(&limits, Some(CABLE + 1), true, NOW), Some(Wanted::Line));
        measuring.copy_came();
        assert_eq!(measuring.wanted(&limits, Some(CABLE), true, later), Some(Wanted::Download));

        let rate = Bitrate::from_mbps(250);
        measuring.ended(Wanted::Download, Ok(Found::Download(rate)), &mut limits, later).unwrap();
        assert_eq!(limits.measured, Some(found(1, Some(rate))), "into the measurement there is");
        assert_eq!(measuring.wanted(&limits, Some(CABLE), true, later), None);

        // A speed test on the same interface keeps the download rate; on another it is read
        // again. Only the speed tests count as results for the page.
        assert_eq!(measuring.shown(None, None, later).done, 1, "the read-back is no speed test");
        let test = Ok(Found::Line(found(2, None)));
        measuring.ended(Wanted::Line, test, &mut limits, later).unwrap();
        assert_eq!(limits.measured, Some(found(2, Some(rate))), "kept on the same interface");
        let moved = LineMeasurement { interface: CABLE + 1, ..found(3, None) };
        measuring.ended(Wanted::Line, Ok(Found::Line(moved)), &mut limits, later).unwrap();
        assert_eq!(limits.measured, Some(moved), "another line: read again");
        assert_eq!(measuring.shown(None, None, later).done, 3);
    }

    #[test]
    fn a_failed_measurement_waits_before_it_is_tried_again() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        let failed = MeasureError::Line("The counters cannot be read.".into());
        assert_eq!(
            measuring.ended(Wanted::Line, Err(failed.clone()), &mut limits, NOW),
            Err(failed)
        );
        assert_eq!(limits, NetworkLimits::default(), "nothing changed");
        let soon = NOW + RETRY - TimeSpan::from_secs(1);
        assert_eq!(measuring.wanted(&limits, None, false, soon), None);
        assert_eq!(measuring.wanted(&limits, None, false, NOW + RETRY), Some(Wanted::Line));
        measuring.ask();
        assert_eq!(measuring.wanted(&limits, None, false, soon), Some(Wanted::Line), "asked");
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
        let game = "Waiting: a game is running.".to_owned();
        let waits = measuring.shown(None, Some(game.clone()), NOW);
        assert_eq!((waits.asks, waits.run), (1, Some(Run::Waiting(game))));
        assert_eq!(measuring.shown(None, None, NOW).run, Some(Run::Starting), "taken, no job yet");

        let ms = TimeSpan::from_millis;
        let upload = At { step: Step::Uploading, since: NOW, sent: 1_000 };
        let run = |millis, sent| measuring.shown(Some((upload, sent)), None, NOW + ms(millis)).run;
        let soon = Some(Run::Uploading { left: 8, rate: None });
        assert_eq!(run(500, 9_000_000), soon, "7.5 s left reads as 8; no rate before a second");
        let rate = Some(Bitrate::from_mbps(84));
        assert_eq!(run(2_000, 21_001_000), Some(Run::Uploading { left: 6, rate }));
        let over = run(9_000, 30_001_000);
        assert!(matches!(over, Some(Run::Uploading { left: 0, .. })), "never below nothing");
        let read = At { step: Step::Reading, since: NOW, sent: 0 };
        let reading = measuring.shown(Some((read, 0)), None, NOW + ms(4_000)).run;
        assert_eq!(reading, Some(Run::Reading { left: 6 }));

        let refused = MeasureError::Line("Could not reach the bucket.".into());
        assert!(measuring.ended(Wanted::Line, Err(refused), &mut limits, NOW).is_err());
        let failed = measuring.shown(None, None, NOW);
        assert_eq!(
            (failed.run, failed.failed.as_deref()),
            (None, Some("Could not reach the bucket."))
        );
        measuring.ask();
        let again = measuring.shown(None, None, NOW);
        assert_eq!((again.asks, again.failed), (2, None), "asked again: the failure is acted on");
        measuring.ended(Wanted::Line, Ok(Found::Line(found(3, None))), &mut limits, NOW).unwrap();
        let done = measuring.shown(None, None, NOW);
        assert_eq!((done.run, done.done, done.failed), (None, 1, None));
    }

    #[test]
    fn the_result_outlives_a_reload_until_the_settings_hold_it() {
        let mut measuring = Measuring::default();
        let mut limits = NetworkLimits::default();
        measuring.ended(Wanted::Line, Ok(Found::Line(found(5, None))), &mut limits, NOW).unwrap();

        // The app has not stored it yet.
        let mut reloaded = NetworkLimits::default();
        measuring.merge(&mut reloaded);
        assert_eq!(reloaded.measured, Some(found(5, None)));
        assert_eq!(measuring.wanted(&reloaded, Some(CABLE), false, NOW), None, "not again");

        // The app stored it, and the user then took the rate limit off by hand.
        let mut stored = NetworkLimits {
            rate_limit: None,
            by_hand: HandSet { rate_limit: true },
            measured: Some(found(5, None)),
            ..NetworkLimits::default()
        };
        let as_stored = stored.clone();
        measuring.merge(&mut stored);
        assert_eq!(stored, as_stored, "the settings hold it: they decide");
    }
}
