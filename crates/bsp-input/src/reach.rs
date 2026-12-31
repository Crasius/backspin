//! How far the mouse of a track moves: the counts that cross a mouse pad drawn over the clip once,
//! one value per clip, so a drawing fits a slow hand and a fast one alike.
//!
//! It makes the 95th percentile of the movement within any 250 ms fill 40 % of the pad
//! ([`AutoCounts`]). It is computed once from the whole track, and a cut writes its source's value
//! into the new file (`crate::file`), so a cut clip draws as its source did.

use crate::sample::MouseSample;
use crate::track::step;

/// The window the movement is measured in.
const WINDOW_MS: u32 = 250;
/// The value of a track without movement.
const DEFAULT_COUNTS: u32 = 2000;
/// The least and the most a track gets.
const COUNTS: (u32, u32) = (50, 200_000);

/// The value of a track (module doc): push every mouse sample in
/// time order, then [`AutoCounts::finish`].
#[derive(Clone, Debug, Default)]
pub struct AutoCounts {
    window: u32,
    sum: [i64; 2],
    /// The movement of each window that had any, as the larger of its two axes.
    moves: Vec<u32>,
}

impl AutoCounts {
    pub fn push(&mut self, sample: &MouseSample) {
        let window = sample.t_ms / WINDOW_MS;
        if window != self.window {
            self.close();
            self.window = window;
        }
        self.sum = step(self.sum, sample);
    }

    fn close(&mut self) {
        let [x, y] = std::mem::take(&mut self.sum);
        let moved = x.unsigned_abs().max(y.unsigned_abs());
        if moved > 0 {
            self.moves.push(u32::try_from(moved).unwrap_or(u32::MAX));
        }
    }

    /// The counts per pad at which the 95th percentile of the windows' movement fills 40 % of
    /// the pad; a default for a track without movement.
    pub fn finish(mut self) -> u32 {
        self.close();
        if self.moves.is_empty() {
            return DEFAULT_COUNTS;
        }
        let rank = (self.moves.len() * 95).div_ceil(100).max(1) - 1;
        let (_, typical, _) = self.moves.select_nth_unstable(rank);
        let counts = u64::from(*typical) * 5 / 2;
        let (least, most) = COUNTS;
        u32::try_from(counts).unwrap_or(most).clamp(least, most)
    }
}

/// The value of a track that is in memory whole.
#[cfg(test)]
pub(crate) fn auto_counts(mouse: &[MouseSample]) -> u32 {
    let mut auto = AutoCounts::default();
    for sample in mouse {
        auto.push(sample);
    }
    auto.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::Buttons;

    fn moved(t_ms: u32, dx: i16) -> MouseSample {
        MouseSample { t_ms, dx, dy: 0, buttons: Buttons::NONE, wheel: 0 }
    }

    #[test]
    fn the_automatic_sensitivity_lets_a_typical_fast_move_fill_two_fifths_of_the_pad() {
        // Twenty windows that move 100 to 2000 counts: the 95th percentile is the 19th, 1900.
        let samples: Vec<MouseSample> = (0..20u32)
            .map(|w| moved(w * 250 + 10, i16::try_from((w + 1) * 100).unwrap()))
            .collect();
        assert_eq!(auto_counts(&samples), 1900 * 5 / 2);
        // Movement that cancels inside one window counts as none; rest counts as none.
        assert_eq!(auto_counts(&[moved(10, 500), moved(20, -500)]), 2000, "the default");
        assert_eq!(auto_counts(&[]), 2000);
        assert_eq!(auto_counts(&[moved(0, 1)]), COUNTS.0, "clamped");
    }
}
