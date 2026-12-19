//! How much decoded sound the decode thread keeps ahead of the output, adapted to the host's load
//! (US-08).
//!
//! Each track's ring holds up to [`CAP`]; the decode thread fills it up to a target. Calm, the
//! target is [`BASELINE`]. While the host is busy (parallel builds on every core) the decode thread
//! may not run for a few hundred milliseconds and the output plays what the rings hold; when they
//! run out, the callback writes silence (an underrun, `Shared::starved`). Two signs of load grow
//! the target, at most once per [`GROW_GAP`] and up to [`CAP`]:
//!
//! - an underrun while the clip plays and its tracks still have sound to decode;
//! - a ring found below [`LOW_WATER`] after it had been full: the decode thread woke too late.
//!
//! After [`CALM`] without a sign the target shrinks by [`STEP_DOWN`] every [`SHRINK_EVERY`] back to
//! the baseline; shrinking discards nothing, the output simply plays the rings down. A larger
//! target adds no latency where the user feels it: pause, volume and mute act in the callback after
//! the rings, and a seek drops the rings.

use bsp_model::time::{TimeSpan, Timestamp};

/// The target on a calm host. Our budget.
pub(crate) const BASELINE: TimeSpan = TimeSpan::from_millis(500);
/// The largest target and each ring's size: 750 KB of stereo `f32` at 48 kHz. Our budget.
pub(crate) const CAP: TimeSpan = TimeSpan::from_secs(2);
/// A filled ring below this is a sign of load. Our budget.
pub(crate) const LOW_WATER: TimeSpan = TimeSpan::from_millis(150);
/// Signs this soon after a growth belong to the same burst. Our budget.
const GROW_GAP: TimeSpan = TimeSpan::from_millis(500);
/// How long the host stays calm before the target shrinks. Our budget.
const CALM: TimeSpan = TimeSpan::from_secs(30);
/// One shrink step, and how often one follows the next. Our budgets.
const STEP_DOWN: TimeSpan = TimeSpan::from_millis(250);
const SHRINK_EVERY: TimeSpan = TimeSpan::from_secs(10);

/// The adaptive target: doubles on load, shrinks step by step when calm.
#[derive(Debug)]
pub(crate) struct Headroom {
    target: TimeSpan,
    strained_at: Option<Timestamp>,
    grown_at: Option<Timestamp>,
    shrunk_at: Option<Timestamp>,
}

impl Default for Headroom {
    fn default() -> Self {
        Self { target: BASELINE, strained_at: None, grown_at: None, shrunk_at: None }
    }
}

impl Headroom {
    pub(crate) fn target(&self) -> TimeSpan {
        self.target
    }

    /// One look at the load at `now`; returns the new target when it changed.
    pub(crate) fn observe(&mut self, strained: bool, now: Timestamp) -> Option<TimeSpan> {
        if strained {
            self.strained_at = Some(now);
            let recent = self.grown_at.is_some_and(|at| now.since(at) < GROW_GAP);
            if recent || self.target >= CAP {
                return None;
            }
            self.target = self.target.mul(2).min(CAP);
            self.grown_at = Some(now);
            return Some(self.target);
        }
        let strained_at = self.strained_at?;
        if self.target <= BASELINE {
            return None;
        }
        let due = match self.shrunk_at {
            Some(at) if at > strained_at => at + SHRINK_EVERY,
            _ => strained_at + CALM,
        };
        if now < due {
            return None;
        }
        self.target = (self.target - STEP_DOWN).max(BASELINE);
        self.shrunk_at = Some(now);
        Some(self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_hns(0) + TimeSpan::from_millis(millis)
    }

    #[test]
    fn an_underrun_grows_the_ring_once_per_burst_up_to_the_cap() {
        let mut headroom = Headroom::default();
        assert_eq!(headroom.observe(false, at(0)), None, "calm stays at the baseline");
        assert_eq!(headroom.observe(true, at(1_000)), Some(TimeSpan::from_secs(1)));
        // The same burst: no second growth within the gap.
        assert_eq!(headroom.observe(true, at(1_200)), None);
        assert_eq!(headroom.observe(true, at(1_600)), Some(CAP));
        assert_eq!(headroom.observe(true, at(3_000)), None, "capped");
        assert_eq!(headroom.target(), CAP);
    }

    #[test]
    fn a_calm_host_shrinks_the_ring_step_by_step_back_to_the_baseline() {
        let mut headroom = Headroom::default();
        headroom.observe(true, at(0));
        assert_eq!(headroom.target(), TimeSpan::from_secs(1));
        assert_eq!(headroom.observe(false, at(29_000)), None, "not calm long enough");
        assert_eq!(headroom.observe(false, at(30_000)), Some(TimeSpan::from_millis(750)));
        assert_eq!(headroom.observe(false, at(35_000)), None, "one step per period");
        assert_eq!(headroom.observe(false, at(40_000)), Some(BASELINE));
        assert_eq!(headroom.observe(false, at(90_000)), None, "never below the baseline");
    }
}
