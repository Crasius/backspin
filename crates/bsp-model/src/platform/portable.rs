//! The clock where no Windows is: in an add-on's module, whose host answers for the time. Nothing
//! there stamps on the QPC timeline (the host does), so it counts from the module's first look.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// From 1601-01-01, where a `FILETIME` starts, to the Unix epoch, in 100 ns units.
const EPOCH_DIFF: u64 = 116_444_736_000_000_000;

/// The time since the first call in nanoseconds, `(counter, ticks per second)`.
pub(crate) fn qpc() -> (i64, i64) {
    static FIRST: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let since = FIRST.get_or_init(Instant::now).elapsed().as_nanos();
    (i64::try_from(since).unwrap_or(i64::MAX), 1_000_000_000)
}

/// The system time as a `FILETIME` value: 100 ns units since 1601-01-01 UTC.
pub(crate) fn filetime_now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    EPOCH_DIFF.saturating_add(u64::try_from(since / 100).unwrap_or(u64::MAX))
}

/// UTC: the host shows times.
pub(crate) const fn utc_offset_minutes() -> i32 {
    0
}

/// UTC, whenever it was: an add-on asks its host for the offset at a time.
pub(crate) const fn utc_offset_minutes_at(_: i64) -> i32 {
    0
}
