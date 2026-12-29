//! How fast a move goes ([`Pace`]), for "about how long it still takes": the bytes of the clips that
//! went over a line or to a folder since it last ran without a wait, over the frames' input time. A
//! clip that was there already says nothing about the speed, and a wait, a hold and a stop start
//! the measuring anew.

use bsp_model::units::ByteSize;

/// Seconds before a time is said (our own: the first clips tell too little).
const SAID_AFTER: f64 = 5.0;

#[derive(Default)]
pub struct Pace {
    /// Since when the move runs, by the frames' input time.
    since: Option<f64>,
    bytes: u64,
}

impl Pace {
    /// The move runs at input time `now`.
    pub fn runs(&mut self, now: f64) {
        self.since.get_or_insert(now);
    }

    /// The move waits, holds or ended.
    pub fn rests(&mut self) {
        *self = Self::default();
    }

    /// A clip of `size` went.
    pub fn carried(&mut self, size: ByteSize) {
        self.bytes = self.bytes.saturating_add(size.as_bytes());
    }

    /// The seconds `left` bytes take at input time `now`, with `part` bytes of the clip on its way
    /// gone; `None` while that is not known.
    #[expect(clippy::cast_precision_loss, reason = "an estimate, not a byte count")]
    pub fn left(&self, now: f64, (left, part): (u64, u64)) -> Option<f64> {
        let ran = now - self.since?;
        let went = self.bytes.saturating_add(part);
        (ran >= SAID_AFTER && went > 0).then(|| left as f64 * ran / went as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_follows_what_went_since_the_move_runs() {
        let mut pace = Pace::default();
        assert_eq!(pace.left(100.0, (10, 10)), None, "it does not run");
        pace.runs(100.0);
        pace.runs(104.0);
        assert_eq!(pace.left(104.0, (1_000, 100)), None, "too early to tell");
        assert_eq!(pace.left(110.0, (1_000, 0)), None, "nothing went");
        pace.carried(ByteSize::from_bytes(400));
        assert_eq!(pace.left(110.0, (1_000, 100)), Some(20.0));
        pace.rests();
        pace.runs(200.0);
        assert_eq!(pace.left(210.0, (1_000, 0)), None, "a wait starts it anew");
    }
}
