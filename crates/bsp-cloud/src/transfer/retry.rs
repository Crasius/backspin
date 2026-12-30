//! What follows a failed call (`docs/architecture.md`, Cloud, The gates, Retries).
//!
//! [`Backoff::after`] turns a [`TargetError`] into what the caller does, by its class:
//!
//! | Class | Next |
//! |---|---|
//! | try again later | wait [`FIRST_WAIT`], doubling with every failure in a row up to [`LONGEST_WAIT`], less a random part of up to a quarter; at least as long as the target asked (`Retry-After`), at most [`LONGEST_WAIT`]; after [`TRIES`] failures in a row, or [`LONGEST`] of waiting, give up |
//! | the target refuses this setup, the target lacks the call | stop the target until the user tests the connection again |
//! | this clip cannot go | skip the clip for [`CLIP_SKIP`] |
//!
//! # The first wait
//! Most failures that may pass are over at once: a connection the target closed while it was not used,
//! a store that sent the part to another place. So the first wait is short. A clip whose other parts are
//! up stands still for it.
//!
//! # Giving up
//! A call that keeps failing in a way that may pass is not tried forever: after [`TRIES`] in a row
//! the transfer ends with the last failure ([`Next::GiveUp`]), and the caller tries the clip again
//! later, from its journal (`crate::journal`, Resume), or with a new upload when the old one is
//! stuck (`super::upload`, A stuck upload). A part waits out its failures on the lane it holds
//! (`super::upload`, Side by side), so a part that waited without a bound held its lane, and the
//! clip its place, for as long as the line stayed bad: with every lane held by such parts, no clip
//! moved, not even one that had only its sidecar left (parts that failed with "connection aborted"
//! on every try for hours grew their waits to 22 to 30 minutes, and no upload moved until a
//! restart). With [`TRIES`] and the waits below, a call gives up after at most
//! 0.3 + 0.6 + .. + 76.8 s = 153 s of waiting, or after [`LONGEST`] when the target asks for longer
//! waits.
//!
//! The random part keeps the retries of two machines of one user from meeting at the target.
//! It comes from a xorshift generator seeded by the caller (the clock), so a test names its
//! seed and gets the same waits every run. All numbers are our own.

use bsp_model::time::TimeSpan;

use crate::target::{ErrorClass, TargetError};

/// The wait after the first failure that may pass.
pub const FIRST_WAIT: TimeSpan = TimeSpan::from_millis(300);
/// The longest wait between two tries, also when the target asks for more.
pub const LONGEST_WAIT: TimeSpan = TimeSpan::from_secs(5 * 60);
/// Tries of one call in a row that fail in a way that may pass, before the caller gives up
/// (module doc, Giving up).
pub const TRIES: u32 = 10;
/// How long a call is waited for in a row before the caller gives up, however few its tries were.
pub const LONGEST: TimeSpan = TimeSpan::from_secs(25 * 60);
/// How long a clip the target will not take is left alone.
pub const CLIP_SKIP: TimeSpan = TimeSpan::from_secs(24 * 3600);

/// What the caller does after a failure (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// Try the same call again after this long.
    RetryIn(TimeSpan),
    /// Stop using the target until the user tests the connection again.
    StopTarget,
    /// Leave this clip alone for this long and show it as failed.
    SkipClip(TimeSpan),
    /// The call failed too often in a row in a way that may pass: end the transfer with the failure;
    /// the clip is tried again later (module doc, Giving up).
    GiveUp,
}

/// The waits of one transfer's failures in a row (module doc).
#[derive(Clone, Debug)]
pub struct Backoff {
    failures: u32,
    waited: TimeSpan,
    random: u64,
}

impl Backoff {
    /// A back-off whose random parts follow from `seed`.
    pub fn new(seed: u64) -> Self {
        // xorshift never leaves zero, so a zero seed gets a fixed odd one.
        let random = if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed };
        Self { failures: 0, waited: TimeSpan::ZERO, random }
    }

    /// The call went through: the next failure starts at [`FIRST_WAIT`] again.
    pub fn succeeded(&mut self) {
        (self.failures, self.waited) = (0, TimeSpan::ZERO);
    }

    /// What follows `error`.
    pub fn after(&mut self, error: &TargetError) -> Next {
        let is_enough = self.failures + 1 >= TRIES || self.waited >= LONGEST;
        match error.class() {
            ErrorClass::Later if is_enough => Next::GiveUp,
            ErrorClass::Later => Next::RetryIn(self.next_wait(error.retry_after)),
            ErrorClass::Refused | ErrorClass::Unsupported => Next::StopTarget,
            ErrorClass::Clip => Next::SkipClip(CLIP_SKIP),
        }
    }

    fn next_wait(&mut self, asked: Option<TimeSpan>) -> TimeSpan {
        let doubled = FIRST_WAIT.mul(1_i64 << self.failures.min(20));
        let full = doubled.min(LONGEST_WAIT);
        self.failures = self.failures.saturating_add(1);
        let quarter = u64::try_from(full.as_hns() / 4).unwrap_or(0).max(1);
        let less = i64::try_from(self.roll() % quarter).unwrap_or(0);
        let wait = TimeSpan::from_hns(full.as_hns() - less);
        let wait = wait.max(asked.unwrap_or(TimeSpan::ZERO).min(LONGEST_WAIT));
        self.waited = self.waited + wait;
        wait
    }

    fn roll(&mut self) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::Problem;

    fn error(problem: Problem) -> TargetError {
        TargetError::new(problem, "test")
    }

    fn wait_of(next: Next) -> TimeSpan {
        match next {
            Next::RetryIn(wait) => wait,
            other => panic!("expected a retry, got {other:?}"),
        }
    }

    /// Regression: the first wait was 5 s, and a clip whose other parts were up in two stood still
    /// for it.
    #[test]
    fn a_failure_that_may_pass_waits_a_moment_doubling_with_jitter_and_gives_up_after_its_tries() {
        assert!(FIRST_WAIT < TimeSpan::from_millis(500));
        for problem in [Problem::Unreachable, Problem::Busy, Problem::Damaged, Problem::Stopped] {
            let mut backoff = Backoff::new(7);
            let (mut full, mut waited) = (FIRST_WAIT, TimeSpan::ZERO);
            for failure in 1..TRIES {
                let wait = wait_of(backoff.after(&error(problem)));
                waited = waited + wait;
                let least = TimeSpan::from_hns(full.as_hns() - full.as_hns() / 4);
                assert!(
                    wait > least && wait <= full,
                    "{problem:?} #{failure}: {wait:?} of {full:?}"
                );
                full = full.mul(2).min(LONGEST_WAIT);
            }
            assert_eq!(backoff.after(&error(problem)), Next::GiveUp, "{problem:?}: try {TRIES}");
            assert!(
                waited > TimeSpan::from_secs(110),
                "a line that is down for a while: {waited:?}"
            );
            backoff.succeeded();
            assert!(wait_of(backoff.after(&error(problem))) <= FIRST_WAIT, "starts over");
        }
    }

    #[test]
    fn the_jitter_differs_between_seeds() {
        let waits = |seed| {
            let mut backoff = Backoff::new(seed);
            (1..TRIES).map(|_| wait_of(backoff.after(&error(Problem::Busy)))).collect::<Vec<_>>()
        };
        assert_ne!(waits(1), waits(2));
    }

    #[test]
    fn the_wait_is_at_least_what_the_target_asked_and_never_above_the_top() {
        let mut backoff = Backoff::new(3);
        let mut slow_down = error(Problem::Busy);
        slow_down.retry_after = Some(TimeSpan::from_secs(120));
        assert_eq!(wait_of(backoff.after(&slow_down)), TimeSpan::from_secs(120));
        slow_down.retry_after = Some(TimeSpan::from_secs(86_400));
        assert_eq!(wait_of(backoff.after(&slow_down)), LONGEST_WAIT);
        for _ in 0..4 {
            assert_eq!(wait_of(backoff.after(&slow_down)), LONGEST_WAIT);
        }
        // It holds its lane no longer, though it has tries left.
        assert_eq!(backoff.after(&slow_down), Next::GiveUp);
    }
}
