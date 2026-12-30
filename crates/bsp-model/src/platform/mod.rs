//! The Win32 calls behind [`crate::time`]: the performance counter and the precise system time
//! of [`crate::time::QpcClock`], and the local UTC offset; and the one behind [`crate::unfinished`],
//! the mark that deletes a file with its last handle.
#![expect(
    unsafe_code,
    reason = "Win32 calls for the clock, the time zone and a file's end; each block is one documented \
              call"
)]

mod doom;

pub use doom::set_doomed;

/// `GetTimeZoneInformation`'s answer while daylight saving time is in effect (winnt.h);
/// `windows-sys` has it only in a feature module nothing else here needs.
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

/// The performance counter and its frequency, `(counter, ticks per second)`.
pub(crate) fn qpc() -> (i64, i64) {
    let mut counter = 0_i64;
    let mut frequency = 0_i64;
    // SAFETY: both pointers are valid, aligned locals; the call cannot fail on Windows XP and later.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&raw mut counter) };
    // SAFETY: as above; the frequency is fixed at boot and never zero on Windows XP and later.
    unsafe {
        windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&raw mut frequency)
    };
    (counter, frequency)
}

/// The system time as a `FILETIME` value: 100 ns units since 1601-01-01 UTC.
pub(crate) fn filetime_now() -> u64 {
    let mut ft = windows_sys::Win32::Foundation::FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: the pointer is a valid, aligned local the call fills.
    unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime(&raw mut ft);
    }
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

/// Minutes to add to UTC for local time at `unix_millis`; 0 when Windows cannot tell.
pub(crate) fn utc_offset_minutes_at(unix_millis: i64) -> i32 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
    };
    /// 1601-01-01 to 1970-01-01, and a minute, in 100 ns.
    const TO_1970: i64 = 116_444_736_000_000_000;
    const MINUTE: i64 = 600_000_000;
    let Some(own) = unix_millis.checked_mul(10_000).and_then(|own| own.checked_add(TO_1970)) else {
        return 0;
    };
    let Ok(ticks) = u64::try_from(own) else { return 0 };
    #[expect(clippy::cast_possible_truncation, reason = "the two halves of the number")]
    let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: both structures are plain integers, for which all zeros is a valid value.
    let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = unsafe { std::mem::zeroed() };
    let mut there = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: both pointers are live, aligned locals.
    let is_read = unsafe { FileTimeToSystemTime(&raw const time, &raw mut utc) } != 0;
    // SAFETY: as above; a null zone means the PC's own.
    let is_known = is_read
        && unsafe {
            SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &raw const utc, &raw mut local)
        } != 0;
    // SAFETY: as above.
    let is_known =
        is_known && unsafe { SystemTimeToFileTime(&raw const local, &raw mut there) } != 0;
    if !is_known {
        return 0;
    }
    let there = (u64::from(there.dwHighDateTime) << 32) | u64::from(there.dwLowDateTime);
    // The way there and back drops what is below a millisecond, so nothing is left over.
    i32::try_from((there.cast_signed() - own) / MINUTE).unwrap_or(0)
}

/// Minutes to add to UTC for local time now; 0 when Windows cannot tell.
pub(crate) fn utc_offset_minutes() -> i32 {
    use windows_sys::Win32::System::Time::{
        GetTimeZoneInformation, TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION,
    };
    // SAFETY: the structure is plain integers and UTF-16 arrays, for which all zeros is a
    // valid value.
    let mut zone: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `zone` is a live, aligned local the call fills.
    let id = unsafe { GetTimeZoneInformation(&raw mut zone) };
    if id == TIME_ZONE_ID_INVALID {
        return 0;
    }
    let bias = if id == TIME_ZONE_ID_DAYLIGHT { zone.DaylightBias } else { zone.StandardBias };
    zone.Bias.saturating_add(bias).saturating_neg()
}
