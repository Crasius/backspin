//! The line of a measurement in real time ([`Real`]): whoever sends or reads waits until its bytes have
//! crossed.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::line::{Flow, Line};

/// What the system's timer wakes late is caught up with.
const LATE: Duration = Duration::from_millis(20);

/// Both directions of the line and the time since it began.
pub(super) struct Real {
    began: Instant,
    /// When the line is free again.
    up: Mutex<Duration>,
    down: Mutex<Duration>,
}

#[expect(clippy::disallowed_methods, reason = "the line of a measurement runs on real time")]
impl Real {
    pub(super) fn begins() -> Self {
        Self { began: Instant::now(), up: Mutex::default(), down: Mutex::default() }
    }

    /// The tenths of a second since it began.
    pub(super) fn tenths(&self) -> usize {
        usize::try_from(self.began.elapsed().as_millis() / 100).unwrap_or(0)
    }

    /// Waits until `bytes` of `flow` have crossed the line.
    pub(super) fn crosses(&self, line: Line, flow: &mut Flow, (bytes, is_up): (usize, bool)) {
        let bytes = u64::try_from(bytes).unwrap_or(0);
        let now = self.began.elapsed();
        let since = now.saturating_sub(LATE);
        let own = flow.crosses(line, bytes, (since, now));
        let all = {
            let free_at = if is_up { &self.up } else { &self.down };
            let mut free_at = free_at.lock().unwrap_or_else(PoisonError::into_inner);
            *free_at = (*free_at).max(since) + line.takes(bytes);
            *free_at
        };
        // Shorter waits than the system's timer add up and are made up later.
        let end = own.max(all);
        if end.saturating_sub(now) > Duration::from_millis(2) {
            waits(end.saturating_sub(self.began.elapsed()));
        }
    }
}

#[expect(clippy::disallowed_methods, reason = "the round trips of a measurement's line")]
pub(super) fn waits(span: Duration) {
    if !span.is_zero() {
        std::thread::sleep(span);
    }
}
