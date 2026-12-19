//! What follows an attempt to read a match's report (`super`, The schedule): a pure function of
//! the attempts so far and the last one's error, so every wait and every final reason is tested
//! without a sleep. Every number is our own.
//!
//! | The attempt's error | Next |
//! |---|---|
//! | `NotYet` | wait 2, 4, 8, 16, 32 s, then final: it did not arrive in time |
//! | `Denied` | one new attempt at once (it reads a fresh credential), then final: refused |
//! | `Busy(s)` | wait `min(s or 10, 60)` s once, then final: busy |
//! | `Failed(reason)` | final, with the reason |
//!
//! The three counts are kept apart: a report that was not there twice and then met a busy
//! provider still gets its one wait.
#![warn(clippy::indexing_slicing)]

use std::time::Duration;

use bsp_integration::ReportError;

/// The waits after a report that is not there yet, in order (module doc).
pub const NOT_YET_WAITS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(32),
];
/// The wait after a busy provider that named none.
pub const BUSY_WAIT: Duration = Duration::from_secs(10);
/// The longest wait a busy provider may ask for.
pub const BUSY_WAIT_MOST: Duration = Duration::from_secs(60);

/// Why a match has no report (module doc): what the user is told, worded by the engine with
/// the provider's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoReport {
    /// It was not there after the last wait.
    NotInTime,
    /// The provider refused the credentials twice.
    Refused,
    /// The provider was busy twice.
    Busy,
    /// The fetch's own reason, in the user's words.
    Failed(String),
}

/// What to do after a failed attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Another attempt after this long; zero is at once.
    Retry(Duration),
    Final(NoReport),
}

/// The failed attempts of one match's fetch (module doc).
#[derive(Clone, Copy, Debug, Default)]
pub struct Schedule {
    not_yet: usize,
    denied: bool,
    busy: bool,
}

impl Schedule {
    /// What follows an attempt that failed with `error`.
    pub fn after(&mut self, error: ReportError) -> Next {
        match error {
            ReportError::NotYet => {
                let wait = NOT_YET_WAITS.get(self.not_yet).copied();
                self.not_yet += 1;
                wait.map_or(Next::Final(NoReport::NotInTime), Next::Retry)
            }
            ReportError::Denied if std::mem::replace(&mut self.denied, true) => {
                Next::Final(NoReport::Refused)
            }
            ReportError::Denied => Next::Retry(Duration::ZERO),
            ReportError::Busy(_) if std::mem::replace(&mut self.busy, true) => {
                Next::Final(NoReport::Busy)
            }
            ReportError::Busy(seconds) => {
                let asked = seconds.map(|s| Duration::from_secs(u64::from(s)));
                Next::Retry(asked.unwrap_or(BUSY_WAIT).min(BUSY_WAIT_MOST))
            }
            ReportError::Failed(reason) => Next::Final(NoReport::Failed(reason)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(secs: u64) -> Next {
        Next::Retry(Duration::from_secs(secs))
    }

    #[test]
    fn a_report_not_there_yet_is_tried_after_growing_waits_and_then_given_up() {
        let mut schedule = Schedule::default();
        let waits: Vec<Next> = (0..6).map(|_| schedule.after(ReportError::NotYet)).collect();
        let expected =
            [secs(2), secs(4), secs(8), secs(16), secs(32), Next::Final(NoReport::NotInTime)];
        assert_eq!(waits, expected);
        assert_eq!(schedule.after(ReportError::NotYet), Next::Final(NoReport::NotInTime));
    }

    #[test]
    fn a_refusal_gets_one_attempt_at_once_and_a_busy_provider_one_bounded_wait() {
        let mut schedule = Schedule::default();
        assert_eq!(schedule.after(ReportError::Denied), secs(0), "a fresh credential");
        assert_eq!(schedule.after(ReportError::Denied), Next::Final(NoReport::Refused));

        let cases = [(None, 10), (Some(3), 3), (Some(0), 0), (Some(600), 60)];
        for (asked, waited) in cases {
            let mut schedule = Schedule::default();
            assert_eq!(schedule.after(ReportError::Busy(asked)), secs(waited), "{asked:?}");
            assert_eq!(schedule.after(ReportError::Busy(asked)), Next::Final(NoReport::Busy));
        }
    }

    #[test]
    fn a_failure_is_final_and_each_kind_of_error_counts_by_itself() {
        let mut schedule = Schedule::default();
        let reason = || "The client is not running".to_owned();
        let failed = schedule.after(ReportError::Failed(reason()));
        assert_eq!(failed, Next::Final(NoReport::Failed(reason())));

        let mut mixed = Schedule::default();
        assert_eq!(mixed.after(ReportError::NotYet), secs(2));
        assert_eq!(mixed.after(ReportError::Busy(None)), secs(10), "its own one wait");
        assert_eq!(mixed.after(ReportError::Denied), secs(0), "its own one attempt");
        assert_eq!(mixed.after(ReportError::NotYet), secs(4), "the waits go on");
        assert_eq!(mixed.after(ReportError::Busy(None)), Next::Final(NoReport::Busy));
    }
}
