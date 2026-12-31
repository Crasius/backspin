//! What the add-ons may have together in one place that is nobody's: a menu that holds the entries of
//! all, a point they give to.
//!
//! - **Half of it is divided among them.** Nobody else gets the part of one, whoever comes first and
//!   however late it answers.
//! - **The other half is for whoever needs more**, up to the most for one.
//! - **What is refused costs nothing**, and only that is left out: what is smaller, and whoever comes
//!   behind, still gets in.

use std::collections::BTreeMap;

/// How much something takes, or may take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    /// Entries of a menu, elements of a list, views.
    pub count: usize,
    /// The words or the data in them.
    pub bytes: usize,
}

impl Share {
    pub const fn new(count: usize, bytes: usize) -> Self {
        Self { count, bytes }
    }

    #[must_use]
    pub const fn and(self, other: Self) -> Self {
        let count = self.count.saturating_add(other.count);
        Self { count, bytes: self.bytes.saturating_add(other.bytes) }
    }

    const fn is_within(self, most: Self) -> bool {
        self.count <= most.count && self.bytes <= most.bytes
    }
}

impl std::iter::Sum for Share {
    fn sum<I: Iterator<Item = Self>>(all: I) -> Self {
        all.fold(Self::default(), Self::and)
    }
}

/// Why something is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// The add-on has as much as one may.
    Own(Share),
    /// All of them have as much as there is, but for what is another one's alone.
    All(Share),
}

/// What there is and who has what of it.
#[derive(Clone, Debug)]
pub struct Budget {
    all: Share,
    most: Share,
    /// The part that is each one's alone.
    sure: Share,
    taken: BTreeMap<String, Share>,
}

impl Budget {
    /// `all` for the add-ons `of` together, of which one may have `most`.
    pub fn new<'a>(all: Share, most: Share, of: impl IntoIterator<Item = &'a str>) -> Self {
        let taken: BTreeMap<_, _> =
            of.into_iter().map(|own| (own.to_owned(), Share::default())).collect();
        let each = 2 * taken.len().max(1);
        let sure = Share { count: all.count / each, bytes: all.bytes / each };
        Self { all, most, sure, taken }
    }

    /// Takes `cost` for `addon`, all of it or nothing.
    pub fn take(&mut self, addon: &str, cost: Share) -> Result<(), Over> {
        let own = self.taken.get(addon).copied().unwrap_or_default().and(cost);
        if !own.is_within(self.most) {
            return Err(Over::Own(self.most));
        }
        if !own.is_within(self.sure) {
            let others = self.taken.iter().filter(|(name, _)| *name != addon);
            let kept = others.map(|(_, own)| Share {
                count: own.count.max(self.sure.count),
                bytes: own.bytes.max(self.sure.bytes),
            });
            if !kept.sum::<Share>().and(own).is_within(self.all) {
                return Err(Over::All(self.all));
            }
        }
        self.taken.insert(addon.to_owned(), own);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(count: usize) -> Share {
        Share::new(count, 0)
    }

    /// Regression: whoever came first took all there was, and one that was too large took the room of
    /// all behind it.
    #[test]
    fn nobody_takes_the_part_of_another_one_and_what_is_refused_costs_nothing() {
        let all = ["first", "second", "third", "last"];
        let mut budget = Budget::new(entries(100), entries(80), all);
        for _ in 0..200 {
            let _more = budget.take("first", entries(1));
        }
        assert_eq!(budget.take("first", entries(1)), Err(Over::All(entries(100))));
        assert_eq!(budget.taken["first"], entries(64), "the part of the others is theirs");
        for own in &all[1..] {
            assert_eq!(budget.take(own, entries(81)), Err(Over::Own(entries(80))));
            assert_eq!(budget.take(own, entries(13)), Err(Over::All(entries(100))));
            assert_eq!(budget.take(own, entries(12)), Ok(()), "{own}");
        }
    }

    #[test]
    fn one_may_have_what_the_others_leave_but_no_more_than_one_may() {
        let mut two = Budget::new(entries(100), entries(60), ["first", "second"]);
        assert_eq!(two.take("first", entries(60)), Ok(()));
        assert_eq!(two.take("first", entries(1)), Err(Over::Own(entries(60))));
        assert_eq!(two.take("second", entries(41)), Err(Over::All(entries(100))));
        assert_eq!(two.take("second", entries(40)), Ok(()));
        let mut data = Budget::new(Share::new(100, 100), Share::new(100, 60), ["first"]);
        assert_eq!(data.take("first", Share::new(1, 61)), Err(Over::Own(Share::new(100, 60))));
        assert_eq!(data.take("first", Share::new(1, 60)), Ok(()));
    }
}
