//! The time base: one clock for video, audio, events and hotkeys (PL-04).
//!
//! A [`Timestamp`] is a point on the QPC timeline in 100 ns units ("hns"), the unit of
//! Windows.Graphics.Capture's `SystemRelativeTime` and of WASAPI's `u64QPCPosition`, so capture
//! and audio stamps compare without conversion. A [`TimeSpan`] is a signed distance in the same
//! unit. Container time bases are derived only at the mux boundary ([`crate::units::TimeBase`]).
//!
//! Code reads time only through a [`Clock`] (RS-ENG-01): [`QpcClock`] in production, the manual
//! clock of the `test-support` feature in tests, so pipeline tests drive time without sleeping.
//! Arithmetic saturates: a stamp near the end of the `i64` range is centuries away, so saturation
//! never changes a real result, and no stamp from outside the process can panic the recorder.

use std::fmt;
use std::ops::{Add, Sub};

use serde::{Deserialize, Serialize};

/// 100 ns units per second.
pub const HNS_PER_SEC: i64 = 10_000_000;
/// 100 ns units per millisecond.
pub const HNS_PER_MILLI: i64 = 10_000;

/// A point on the QPC timeline in 100 ns units.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Timestamp(i64);

/// A signed distance between two [`Timestamp`]s in 100 ns units.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct TimeSpan(i64);

impl Timestamp {
    /// The stamp from a raw 100 ns value on the QPC timeline (a WGC `SystemRelativeTime`, a
    /// WASAPI QPC position).
    pub const fn from_hns(hns: i64) -> Self {
        Self(hns)
    }

    /// Converts a raw performance-counter value with its frequency, the way Windows derives
    /// `SystemRelativeTime`: `counter * 10^7 / frequency`. A zero or negative frequency yields 0.
    pub fn from_qpc(counter: i64, frequency: i64) -> Self {
        if frequency <= 0 {
            return Self(0);
        }
        let hns = i128::from(counter) * i128::from(HNS_PER_SEC) / i128::from(frequency);
        Self(i64::try_from(hns).unwrap_or(if hns < 0 { i64::MIN } else { i64::MAX }))
    }

    pub const fn as_hns(self) -> i64 {
        self.0
    }

    /// The span from `earlier` to `self`; negative when `earlier` is later.
    pub const fn since(self, earlier: Self) -> TimeSpan {
        TimeSpan(self.0.saturating_sub(earlier.0))
    }
}

impl TimeSpan {
    pub const ZERO: Self = Self(0);

    pub const fn from_hns(hns: i64) -> Self {
        Self(hns)
    }

    pub const fn from_millis(ms: i64) -> Self {
        Self(ms.saturating_mul(HNS_PER_MILLI))
    }

    pub const fn from_secs(secs: i64) -> Self {
        Self(secs.saturating_mul(HNS_PER_SEC))
    }

    pub const fn as_hns(self) -> i64 {
        self.0
    }

    /// Whole milliseconds, rounded toward zero.
    pub const fn as_millis(self) -> i64 {
        self.0 / HNS_PER_MILLI
    }

    /// Whole milliseconds, rounded to the nearest.
    const fn nearest_millis(self) -> i64 {
        self.0.saturating_add(HNS_PER_MILLI / 2).div_euclid(HNS_PER_MILLI)
    }

    /// Seconds as a float, for display and UI geometry only (RS-DO-04: never media time).
    #[expect(clippy::cast_precision_loss, reason = "display value; spans stay far below 2^52 hns")]
    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / HNS_PER_SEC as f64
    }

    /// A span from display seconds (a slider, a typed value), rounded to the nearest 100 ns.
    #[expect(clippy::cast_possible_truncation, reason = "clamped to the i64 range first")]
    pub fn from_secs_f64(secs: f64) -> Self {
        let hns = (secs * 1e7).round();
        if hns.is_nan() {
            return Self::ZERO;
        }
        Self(hns.clamp(-9.2e18, 9.2e18) as i64)
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    #[must_use]
    pub const fn abs(self) -> Self {
        Self(self.0.saturating_abs())
    }

    /// `self * factor`, saturating.
    #[must_use]
    pub const fn mul(self, factor: i64) -> Self {
        Self(self.0.saturating_mul(factor))
    }

    #[must_use]
    pub fn min(self, other: Self) -> Self {
        Ord::min(self, other)
    }

    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Ord::max(self, other)
    }
}

impl Add<TimeSpan> for Timestamp {
    type Output = Self;
    fn add(self, rhs: TimeSpan) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }
}

impl Sub<TimeSpan> for Timestamp {
    type Output = Self;
    fn sub(self, rhs: TimeSpan) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}

/// The wall time `rhs` later, to the nearest millisecond.
impl Add<TimeSpan> for WallTime {
    type Output = Self;
    fn add(self, rhs: TimeSpan) -> Self {
        Self(self.0.saturating_add(rhs.nearest_millis()))
    }
}

impl Sub for Timestamp {
    type Output = TimeSpan;
    fn sub(self, rhs: Self) -> TimeSpan {
        self.since(rhs)
    }
}

impl Add for TimeSpan {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }
}

impl Sub for TimeSpan {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}

/// `m:ss` below an hour, `h:mm:ss` above; negative spans get a leading minus.
impl fmt::Display for TimeSpan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let secs = self.0.unsigned_abs() / HNS_PER_SEC.unsigned_abs();
        let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
        if h > 0 { write!(f, "{sign}{h}:{m:02}:{s:02}") } else { write!(f, "{sign}{m}:{s:02}") }
    }
}

/// Wall-clock time as milliseconds since the Unix epoch, UTC. Used for names and dates of clips
/// only; ordering and media time always use [`Timestamp`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct WallTime(i64);

/// Civil date and time in UTC, from [`WallTime::to_civil`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millis: u16,
}

impl WallTime {
    pub const fn from_unix_millis(ms: i64) -> Self {
        Self(ms)
    }

    pub const fn as_unix_millis(self) -> i64 {
        self.0
    }

    /// The time shifted by a UTC offset in minutes (local time for display and file names).
    #[must_use]
    pub const fn with_offset_minutes(self, minutes: i32) -> Self {
        Self(self.0.saturating_add(minutes as i64 * 60_000))
    }

    /// The civil date and time (proleptic Gregorian calendar, Howard Hinnant's days-to-civil).
    #[expect(clippy::cast_possible_truncation, reason = "each field is reduced to its range first")]
    #[expect(clippy::cast_sign_loss, reason = "rem_euclid results are non-negative")]
    pub fn to_civil(self) -> CivilTime {
        let days = self.0.div_euclid(86_400_000);
        let ms_of_day = self.0.rem_euclid(86_400_000);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        CivilTime {
            year: year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            month: month as u8,
            day: day as u8,
            hour: (ms_of_day / 3_600_000) as u8,
            minute: (ms_of_day / 60_000 % 60) as u8,
            second: (ms_of_day / 1000 % 60) as u8,
            millis: (ms_of_day % 1000) as u16,
        }
    }
}

/// The source of time for everything that stamps or waits (RS-ENG-01).
pub trait Clock: Send + Sync {
    /// Now on the QPC timeline.
    fn now(&self) -> Timestamp;
    /// Now on the wall clock (UTC).
    fn wall_now(&self) -> WallTime;
}

/// Minutes to add to UTC for local time now (`+60` in Central European winter time); 0 when
/// Windows cannot tell. For [`WallTime::with_offset_minutes`]: clip names, the daily budget and
/// the upload hours.
pub fn utc_offset_minutes() -> i32 {
    crate::platform::utc_offset_minutes()
}

/// Minutes to add to UTC for local time at `time`, by the rules Windows has for that year; 0 when
/// Windows cannot tell.
pub fn utc_offset_minutes_at(time: WallTime) -> i32 {
    crate::platform::utc_offset_minutes_at(time.as_unix_millis())
}

/// The production clock: `QueryPerformanceCounter` and `GetSystemTimePreciseAsFileTime`.
#[derive(Clone, Copy, Debug, Default)]
pub struct QpcClock;

impl Clock for QpcClock {
    fn now(&self) -> Timestamp {
        let (counter, frequency) = crate::platform::qpc();
        Timestamp::from_qpc(counter, frequency)
    }

    fn wall_now(&self) -> WallTime {
        // FILETIME counts 100 ns since 1601; the Unix epoch is 11 644 473 600 s later.
        const EPOCH_DIFF_MS: i64 = 11_644_473_600_000;
        let ms = i64::try_from(crate::platform::filetime_now() / 10_000).unwrap_or(i64::MAX);
        WallTime(ms.saturating_sub(EPOCH_DIFF_MS))
    }
}

#[cfg(any(test, feature = "test-support"))]
pub use manual::ManualClock;

#[cfg(any(test, feature = "test-support"))]
mod manual {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    use super::{Clock, TimeSpan, Timestamp, WallTime};

    /// A clock that moves only when the test says so. Clones share one time.
    #[derive(Clone, Debug, Default)]
    pub struct ManualClock {
        hns: Arc<AtomicI64>,
        wall_ms: Arc<AtomicI64>,
    }

    impl ManualClock {
        /// A clock at `start` on the QPC timeline and at `wall` on the wall clock.
        pub fn new(start: Timestamp, wall: WallTime) -> Self {
            Self {
                hns: Arc::new(AtomicI64::new(start.as_hns())),
                wall_ms: Arc::new(AtomicI64::new(wall.as_unix_millis())),
            }
        }

        /// Moves both clocks forward by `span`.
        pub fn advance(&self, span: TimeSpan) {
            self.hns.fetch_add(span.as_hns(), Ordering::SeqCst);
            self.wall_ms.fetch_add(span.as_millis(), Ordering::SeqCst);
        }

        /// Sets the QPC time; the wall clock stays.
        pub fn set(&self, at: Timestamp) {
            self.hns.store(at.as_hns(), Ordering::SeqCst);
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_hns(self.hns.load(Ordering::SeqCst))
        }

        fn wall_now(&self) -> WallTime {
            WallTime::from_unix_millis(self.wall_ms.load(Ordering::SeqCst))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qpc_conversion_matches_windows_formula_without_overflow() {
        // 10 MHz counters map 1:1; a 3 MHz counter after 30 days of uptime still converts exactly.
        assert_eq!(Timestamp::from_qpc(123_456_789, 10_000_000).as_hns(), 123_456_789);
        let thirty_days = 3_000_000_i64 * 86_400 * 30;
        assert_eq!(Timestamp::from_qpc(thirty_days, 3_000_000).as_hns(), HNS_PER_SEC * 86_400 * 30);
        assert_eq!(Timestamp::from_qpc(i64::MAX, 1).as_hns(), i64::MAX);
        assert_eq!(Timestamp::from_qpc(5, 0).as_hns(), 0);
    }

    #[test]
    fn spans_display_as_clock_time() {
        assert_eq!(TimeSpan::from_secs(5).to_string(), "0:05");
        assert_eq!(TimeSpan::from_secs(125).to_string(), "2:05");
        assert_eq!(TimeSpan::from_secs(3725).to_string(), "1:02:05");
        assert_eq!(TimeSpan::from_secs(-65).to_string(), "-1:05");
    }

    #[test]
    fn civil_time_matches_known_dates() {
        let c = WallTime::from_unix_millis(0).to_civil();
        assert_eq!((c.year, c.month, c.day, c.hour), (1970, 1, 1, 0));
        // 2026-11-06 21:30:15.250 UTC
        let c = WallTime::from_unix_millis(1_794_000_615_250).to_civil();
        assert_eq!(
            (c.year, c.month, c.day, c.hour, c.minute, c.second, c.millis),
            (2026, 11, 6, 21, 30, 15, 250)
        );
        // a leap day
        let c = WallTime::from_unix_millis(1_709_164_800_000).to_civil();
        assert_eq!((c.year, c.month, c.day), (2024, 2, 29));
    }
}
