//! What is to be done at a time ([`Times`]). One that nobody wants any more is gone at once, so a
//! thousand cancelled sleeps leave nothing behind.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::time::Duration;

use bsp_model::time::{TimeSpan, Timestamp};

/// A time something is due, and its number among all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Due(Timestamp, u64);

pub(crate) struct Times<T> {
    due: BTreeMap<Due, T>,
    number: u64,
}

impl<T> Default for Times<T> {
    fn default() -> Self {
        Self { due: BTreeMap::new(), number: 0 }
    }
}

impl<T> Times<T> {
    /// `None` for a time the clock does not reach.
    pub(crate) fn add(&mut self, now: Timestamp, after: Duration, what: T) -> Option<Due> {
        self.number += 1;
        let after = i64::try_from(after.as_nanos() / 100).ok()?;
        let due = Due(Timestamp::from_hns(now.as_hns().checked_add(after)?), self.number);
        self.due.insert(due, what);
        Some(due)
    }

    pub(crate) fn cancel(&mut self, due: Due) {
        self.due.remove(&due);
    }

    /// How long until the next one; `None` while there is none.
    pub(crate) fn wait(&self, now: Timestamp) -> Option<Duration> {
        let (due, _) = self.due.first_key_value()?;
        let left = due.0.since(now).max(TimeSpan::ZERO);
        Some(Duration::from_nanos(left.as_hns().unsigned_abs().saturating_mul(100)))
    }

    /// The next one, once its time has come.
    pub(crate) fn take(&mut self, now: Timestamp) -> Option<T> {
        let own = self.due.first_entry()?;
        (own.key().0 <= now).then(|| own.remove())
    }
}

impl<T: Debug> Times<T> {
    /// All of them in their order, in words for a log.
    pub(crate) fn all(&self) -> Vec<(Timestamp, String)> {
        self.due.iter().map(|(due, what)| (due.0, format!("{what:?}"))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn what_was_cancelled_leaves_nothing_and_the_others_come_in_their_order() {
        let (mut own, now) = (Times::default(), Timestamp::from_hns(1));
        for _ in 0..1000 {
            let due = own.add(now, 3600 * SECOND, "never").unwrap();
            own.cancel(due);
        }
        assert_eq!((own.due.len(), own.wait(now)), (0, None));

        own.add(now, 2 * SECOND, "later");
        own.add(now, SECOND, "soon");
        assert_eq!(own.add(now, Duration::MAX, "never"), None);
        assert_eq!((own.wait(now), own.take(now)), (Some(SECOND), None));
        let later = now + TimeSpan::from_secs(2);
        assert_eq!(
            [own.take(later), own.take(later), own.take(later)],
            [Some("soon"), Some("later"), None]
        );
    }
}
