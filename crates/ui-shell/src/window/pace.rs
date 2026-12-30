//! No more frames than the window's display shows ([`Pace`]).
//!
//! Windows hands out the swap chain's slots in the rhythm of the fastest display, wherever the window
//! stands (measured: a window on a display with 165 Hz beside one with 240 Hz drew 240 frames a
//! second). So a window on a slower display keeps that display's rhythm itself. On the fastest one the
//! slots are the rhythm and nothing is added.

use bsp_model::time::{TimeSpan, Timestamp};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pace {
    /// The time between two pictures of the display; none where the slots are the rhythm.
    period: Option<TimeSpan>,
    /// The same wherever it is.
    own: Option<TimeSpan>,
    next: Option<Timestamp>,
}

impl Pace {
    /// The rhythm of a display with `own` thousandths of a Hertz, where the fastest has `fastest`.
    pub(crate) fn of(own: Option<u32>, fastest: Option<u32>) -> Self {
        // 59,940 and 60,000 are one rhythm.
        let is_slower = |own: u32| fastest.is_some_and(|fastest| own < fastest - fastest / 50);
        let own = own.filter(|own| *own > 0);
        let length = |own| TimeSpan::from_hns(10_000_000_000 / i64::from(own));
        let period = own.filter(|own| is_slower(*own)).map(length);
        Self { period, own: own.map(length), next: None }
    }

    /// How long the display shows a picture; one of 60 a second when Windows does not say.
    pub(crate) fn period(&self) -> TimeSpan {
        self.own.unwrap_or(TimeSpan::from_hns(10_000_000 / 60))
    }

    /// No frame is drawn before this.
    pub(crate) fn floor(&self) -> Option<Timestamp> {
        self.next
    }

    /// A frame was drawn at `now`. The next one is a period after the time this one was meant for, so
    /// the rate holds although the slots do not fall together with it; after a pause it starts anew.
    pub(crate) fn drew(&mut self, now: Timestamp) {
        let Some(period) = self.period else { return };
        let meant = self.next.filter(|next| now - *next < period).unwrap_or(now);
        self.next = Some(meant + period);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frames drawn in a second when every slot of a 240 Hz display could take one.
    fn drawn(mut pace: Pace) -> usize {
        let slots = (0..240).map(|slot| Timestamp::from_hns(slot * 10_000_000 / 240));
        let mut count = 0;
        for slot in slots {
            if pace.floor().is_none_or(|floor| slot >= floor) {
                pace.drew(slot);
                count += 1;
            }
        }
        count
    }

    #[test]
    fn a_window_draws_as_often_as_its_own_display_shows() {
        let cases = [
            (Some(165_000), Some(240_000), 165),
            (Some(60_000), Some(240_000), 60),
            (Some(239_760), Some(240_000), 240),
            (Some(240_000), Some(240_000), 240),
            (None, Some(240_000), 240),
            (Some(0), Some(240_000), 240),
            (Some(60_000), None, 240),
        ];
        for (own, fastest, expected) in cases {
            let count = drawn(Pace::of(own, fastest));
            assert!(count.abs_diff(expected) <= 1, "{own:?} of {fastest:?}: {count}");
        }
    }

    #[test]
    fn a_pause_is_not_made_up_for() {
        let mut pace = Pace::of(Some(60_000), Some(240_000));
        pace.drew(Timestamp::from_hns(0));
        let later = Timestamp::from_hns(50_000_000);
        pace.drew(later);
        assert_eq!(pace.floor(), Some(later + TimeSpan::from_hns(166_666)));
    }
}
