//! Column sets of one text band: one bit per grid column, in the word layout of a
//! `ClassMasks` row (bit `x % 32` of word `x / 32`), so the rule works on whole words.
//!
//! [`Columns::fill_at_least`] marks the columns that hold at least `k` cells of a class within a
//! band of rows with a bit-sliced counter: plane `j` holds the columns seen at least `j + 1`
//! times, and each row word updates the planes with two bit operations per plane. That is a few
//! hundred word operations for a 512-column band, against tens of thousands of single-cell reads.
//! The runs of set columns and the search for the word left of a name then walk set bits with
//! `trailing_zeros` and `leading_zeros`.

use bsp_model::detect::ClassMasks;

/// The most bit planes the counter keeps: `k` is at most this.
pub const MAX_PLANES: usize = 8;

/// A run of set columns, both ends inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub left: u16,
    pub right: u16,
}

impl Run {
    /// Cells from the first to the last column.
    pub const fn width(self) -> u16 {
        self.right - self.left + 1
    }
}

/// A set of columns of a grid `width` cells wide.
#[derive(Clone, Debug)]
pub struct Columns {
    width: u16,
    words: Vec<u32>,
}

impl Columns {
    pub fn new(width: u16) -> Self {
        Self { width, words: vec![0; usize::from(width).div_ceil(32)] }
    }

    /// Marks the columns with at least `k` (1 to [`MAX_PLANES`]) cells of `class` in `rows`: a
    /// band of rows, or rows taken at a step from one (`crate::feed`).
    pub fn fill_at_least(
        &mut self,
        masks: &ClassMasks,
        class: u8,
        rows: &(impl Iterator<Item = u16> + Clone),
        k: u8,
    ) {
        let k = usize::from(k).clamp(1, MAX_PLANES);
        let last = self.words.len().saturating_sub(1);
        let tail = match self.width % 32 {
            0 => u32::MAX,
            bits => (1 << bits) - 1,
        };
        for (i, out) in self.words.iter_mut().enumerate() {
            let mut planes = [0_u32; MAX_PLANES];
            for y in rows.clone() {
                let word = masks.row(class, y).get(i).copied().unwrap_or(0);
                for j in (1..k).rev() {
                    let below = planes.get(j - 1).copied().unwrap_or(0);
                    if let Some(plane) = planes.get_mut(j) {
                        *plane |= below & word;
                    }
                }
                if let Some(first) = planes.first_mut() {
                    *first |= word;
                }
            }
            let at_least = planes.get(k - 1).copied().unwrap_or(0);
            *out = if i == last { at_least & tail } else { at_least };
        }
    }

    /// Sets every column in `cols` (tests and synthetic fixtures).
    #[cfg(test)]
    pub fn set_range(&mut self, cols: std::ops::Range<u16>) {
        for x in cols.filter(|&x| x < self.width) {
            if let Some(word) = self.words.get_mut(usize::from(x / 32)) {
                *word |= 1 << (x % 32);
            }
        }
    }

    /// The first set column at or after `from`.
    fn next_set(&self, from: u16) -> Option<u16> {
        let mut i = usize::from(from / 32);
        let mut word = self.words.get(i)? & (u32::MAX << (from % 32));
        loop {
            if word != 0 {
                let x = u16::try_from(i * 32).ok()? + u16::try_from(word.trailing_zeros()).ok()?;
                return (x < self.width).then_some(x);
            }
            i += 1;
            word = *self.words.get(i)?;
        }
    }

    /// The last set column in `lo..end`.
    fn prev_set(&self, lo: u16, end: u16) -> Option<u16> {
        if end <= lo {
            return None;
        }
        let top = end - 1;
        let mut i = usize::from(top / 32);
        let mut word = self.words.get(i)? & (u32::MAX >> (31 - top % 32));
        loop {
            if word != 0 {
                let bit = 31 - u16::try_from(word.leading_zeros()).ok()?;
                let x = u16::try_from(i * 32).ok()? + bit;
                return (x >= lo).then_some(x);
            }
            i = i.checked_sub(1)?;
            word = *self.words.get(i)?;
        }
    }

    /// The runs of set columns, left to right; a run continues across at most `max_gap` empty
    /// columns.
    pub fn runs(&self, max_gap: u16) -> Runs<'_> {
        Runs { columns: self, from: 0, max_gap }
    }

    /// The rightmost run that ends left of `end`, clipped to start at `lo` or later; a run
    /// continues across at most `max_gap` empty columns.
    pub fn last_run_before(&self, lo: u16, end: u16, max_gap: u16) -> Option<Run> {
        let right = self.prev_set(lo, end)?;
        let mut left = right;
        while let Some(prev) = self.prev_set(lo, left)
            && left - prev <= max_gap.saturating_add(1)
        {
            left = prev;
        }
        Some(Run { left, right })
    }
}

/// The iterator of [`Columns::runs`].
pub struct Runs<'a> {
    columns: &'a Columns,
    from: u16,
    max_gap: u16,
}

impl Iterator for Runs<'_> {
    type Item = Run;

    fn next(&mut self) -> Option<Run> {
        let left = self.columns.next_set(self.from)?;
        let mut right = left;
        while let Some(next) = self.columns.next_set(right.saturating_add(1))
            && next - right <= self.max_gap.saturating_add(1)
        {
            right = next;
        }
        // `right < width <= u16::MAX`, so the next search start fits.
        self.from = right.saturating_add(1);
        Some(Run { left, right })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_least_k_counts_cells_per_column_within_the_band() {
        let mut masks = ClassMasks::new(70, 6, 1);
        for (x, ys) in [(3_u16, &[1_u16, 2][..]), (40, &[1]), (65, &[0, 4]), (66, &[1, 2, 3])] {
            for &y in ys {
                masks.set(0, x, y);
            }
        }
        let mut cols = Columns::new(70);
        cols.fill_at_least(&masks, 0, &(1..4), 2);
        assert_eq!(
            cols.runs(0).collect::<Vec<_>>(),
            [Run { left: 3, right: 3 }, Run { left: 66, right: 66 }]
        );
        cols.fill_at_least(&masks, 0, &(0..6), 1);
        // Columns 65 and 66 are neighbours, so they form one run.
        assert_eq!(
            cols.runs(0).collect::<Vec<_>>(),
            [Run { left: 3, right: 3 }, Run { left: 40, right: 40 }, Run { left: 65, right: 66 }]
        );
        cols.fill_at_least(&masks, 0, &(0..6), 3);
        assert_eq!(cols.runs(0).collect::<Vec<_>>(), [Run { left: 66, right: 66 }]);
    }

    #[test]
    fn runs_bridge_gaps_up_to_the_limit_across_word_edges() {
        let mut cols = Columns::new(100);
        cols.set_range(28..34);
        cols.set_range(37..40);
        cols.set_range(45..46);
        cols.set_range(98..100);
        // Gap of 3 empty columns (34..37) joins with max_gap 3; gap of 5 (40..45) does not.
        let runs: Vec<_> = cols.runs(3).collect();
        assert_eq!(
            runs,
            [Run { left: 28, right: 39 }, Run { left: 45, right: 45 }, Run { left: 98, right: 99 }]
        );
        assert_eq!(runs[0].width(), 12);
    }

    #[test]
    fn the_last_run_before_a_column_stops_at_the_search_window() {
        let mut cols = Columns::new(200);
        cols.set_range(10..20);
        cols.set_range(22..60);
        cols.set_range(70..80);
        assert_eq!(cols.last_run_before(0, 70, 2), Some(Run { left: 10, right: 59 }));
        assert_eq!(cols.last_run_before(0, 70, 1), Some(Run { left: 22, right: 59 }));
        assert_eq!(cols.last_run_before(30, 70, 2), Some(Run { left: 30, right: 59 }));
        assert_eq!(cols.last_run_before(0, 10, 2), None);
        assert_eq!(cols.last_run_before(65, 70, 2), None);
    }
}
