//! What is to be done at a time ([`Times`]). One that nobody wants any more is gone at once, so a
//! thousand cancelled sleeps leave nothing behind.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// A time something is due, and its number among all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Due(Instant, u64);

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
    pub(crate) fn add(&mut self, now: Instant, after: Duration, what: T) -> Option<Due> {
        self.number += 1;
        let due = Due(now.checked_add(after)?, self.number);
        self.due.insert(due, what);
        Some(due)
    }

    pub(crate) fn cancel(&mut self, due: Due) {
        self.due.remove(&due);
    }

    /// How long until the next one; `None` while there is none.
    pub(crate) fn wait(&self, now: Instant) -> Option<Duration> {
        let (due, _) = self.due.first_key_value()?;
        Some(due.0.saturating_duration_since(now))
    }

    /// The next one, once its time has come.
    pub(crate) fn take(&mut self, now: Instant) -> Option<T> {
        let own = self.due.first_entry()?;
        (own.key().0 <= now).then(|| own.remove())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    #[expect(clippy::disallowed_methods, reason = "some time to count from")]
    fn what_was_cancelled_leaves_nothing_and_the_others_come_in_their_order() {
        let (mut own, now) = (Times::default(), Instant::now());
        for _ in 0..1000 {
            let due = own.add(now, 3600 * SECOND, "never").unwrap();
            own.cancel(due);
        }
        assert_eq!((own.due.len(), own.wait(now)), (0, None));

        own.add(now, 2 * SECOND, "later");
        own.add(now, SECOND, "soon");
        assert_eq!(own.add(now, Duration::MAX, "never"), None);
        assert_eq!((own.wait(now), own.take(now)), (Some(SECOND), None));
        let later = now + 2 * SECOND;
        assert_eq!(
            [own.take(later), own.take(later), own.take(later)],
            [Some("soon"), Some("later"), None]
        );
    }
}
