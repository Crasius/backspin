//! The clip's lock across processes: a named mutex in the session's namespace
//! (`crate::library::lock`).
//!
//! A mutex and not a lock file: the system releases it when its holder dies, so a crashed
//! writer never locks a clip for good. The next writer then gets it as abandoned
//! (`WAIT_ABANDONED` \[docs: `WaitForSingleObject`\]), which is as good as free here: a sidecar
//! write is one atomic rename, so the file is whole either way.
//!
//! A mutex belongs to the thread that took it and must be released by that thread
//! \[docs: `ReleaseMutex`\], so [`HeldMutex`] is not `Send`.
//!
//! The wait's bound, when the caller gives one, is a deadline on the QPC clock
//! (`bsp_model::time::QpcClock`), the clock the rest of the app measures with. `WaitForSingleObject` times its timeout on the system's timer
//! ticks and may return up to a tick before it \[docs: `Sleep`, "the thread may sleep for less
//! than the specified length"\]: a writer measured 1.9990 s of a 2 s bound. A wait
//! that ends early on the QPC clock waits again for what is left, so a writer never gives up
//! before its bound.

use std::io;
use std::marker::PhantomData;
use std::time::Duration;

use bsp_model::time::{Clock, HNS_PER_MILLI, QpcClock, TimeSpan};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject,
};
use windows::core::HSTRING;

use super::to_io;

/// A named mutex this thread holds; released and closed on drop.
#[derive(Debug)]
pub(crate) struct HeldMutex {
    handle: HANDLE,
    /// Bound to the taking thread (module doc).
    _thread: PhantomData<*const ()>,
}

impl HeldMutex {
    /// Takes the mutex `name`, creating it when no process holds a handle to it, and waits up
    /// to `wait` for another holder to release it, without a bound when there is none.
    /// `TimedOut` when it stays held.
    pub(crate) fn take(name: &str, wait: Option<Duration>) -> io::Result<Self> {
        let name = HSTRING::from(name);
        // SAFETY: the name is a valid null-terminated wide string that outlives the call;
        // default security, not owned at creation.
        let handle = unsafe { CreateMutexW(None, false, &name) }.map_err(|e| to_io(&e))?;
        let deadline = wait.map(|wait| {
            let bound = i64::try_from(wait.as_nanos() / 100).unwrap_or(i64::MAX);
            QpcClock.now() + TimeSpan::from_hns(bound)
        });
        let waited = loop {
            let left = deadline.map_or(INFINITE, |end| millis_up(end.since(QpcClock.now())));
            // SAFETY: the handle is the live mutex this call just opened.
            let waited = unsafe { WaitForSingleObject(handle, left) };
            // The wait's own timer counts in clock ticks and may end a tick early (module doc).
            if waited != WAIT_TIMEOUT || deadline.is_none_or(|end| QpcClock.now() >= end) {
                break waited;
            }
        };
        if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
            return Ok(Self { handle, _thread: PhantomData });
        }
        let error = if waited == WAIT_TIMEOUT {
            io::Error::new(io::ErrorKind::TimedOut, "another program is changing this clip")
        } else {
            io::Error::last_os_error()
        };
        // SAFETY: the handle is owned here and closed once; the mutex was not taken.
        let _leaked_on_failure = unsafe { CloseHandle(handle) };
        Err(error)
    }
}

/// `left` in whole milliseconds, rounded up so a wait never ends before it; none when it is
/// over, and below `INFINITE` for the longest.
fn millis_up(left: TimeSpan) -> u32 {
    let hns = left.as_hns().max(0).unsigned_abs();
    u32::try_from(hns.div_ceil(HNS_PER_MILLI.unsigned_abs())).unwrap_or(u32::MAX - 1)
}

impl Drop for HeldMutex {
    fn drop(&mut self) {
        // A destructor has no one to report to; a failed release ends with the handle's close,
        // which abandons the mutex to the next waiter.
        // SAFETY: this thread took the mutex in `take` and releases it once.
        let _abandoned_on_failure = unsafe { ReleaseMutex(self.handle) };
        // SAFETY: the handle is owned by this value and closed exactly once, here.
        let _leaked_on_failure = unsafe { CloseHandle(self.handle) };
    }
}
