//! The processor time of the calling thread.

#![expect(unsafe_code, reason = "GetThreadTimes on the calling thread")]

use std::time::Duration;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};

/// How long the calling thread has worked since it started; zero when Windows does not say.
pub fn thread_time() -> Duration {
    let (mut born, mut died) = (FILETIME::default(), FILETIME::default());
    let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
    // SAFETY: a pseudo handle that needs no closing.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the four pointers are valid locals the call writes.
    let asked = unsafe {
        GetThreadTimes(thread, &raw mut born, &raw mut died, &raw mut kernel, &raw mut user)
    };
    if asked.is_err() {
        return Duration::ZERO;
    }
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)).saturating_mul(100))
}
