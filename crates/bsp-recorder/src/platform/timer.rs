//! A periodic timer a thread waits on beside its other handles: the clock of the drains
//! (`crate::input`, submodule `drain`).
//!
//! \[docs: `CreateWaitableTimerExW`, `SetWaitableTimer`\] The timer is made with
//! `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` ("for time-critical situations when short expiration
//! delays on the order of a few milliseconds are unacceptable", Windows 10 version 1803 and later),
//! so a period of 2 ms needs no `timeBeginPeriod` and changes no other program's timer resolution.
//! Without the manual-reset flag "the system automatically resets the timer after releasing a
//! single waiting thread", and a signalled timer "remains in this state until a thread completes a
//! wait operation": a thread that is late for some periods finds it signalled once, not once per
//! missed period. The feed tests' drain counts show that the period holds at 2 ms.

#[cfg(test)]
use std::cell::Cell;
use std::io;
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
#[cfg(test)]
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateWaitableTimerExW,
    SetWaitableTimer, TIMER_ALL_ACCESS,
};
#[cfg(test)]
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::core::PCWSTR;

use super::{OwnedHandle, to_io};

/// A high-resolution periodic timer (module doc); it does not run until [`Self::start`].
pub(crate) struct PeriodTimer {
    handle: OwnedHandle,
    #[cfg(test)]
    refuses: Cell<bool>,
}

impl PeriodTimer {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name; the flags and the access are constants.
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        };
        Ok(Self {
            handle: OwnedHandle(timer.map_err(|e| to_io(&e))?),
            #[cfg(test)]
            refuses: Cell::new(false),
        })
    }

    /// The next [`Self::start`] fails.
    #[cfg(test)]
    pub(crate) fn refuse_start(&self) {
        self.refuses.set(true);
    }

    /// Signals the timer `every` from now on, first one period from now; `every` is whole
    /// milliseconds \[docs: `lPeriod`\]. A start while it runs replaces its period.
    pub(crate) fn start(&self, every: Duration) -> io::Result<()> {
        #[cfg(test)]
        if self.refuses.take() {
            return Err(io::Error::other("the test refused the timer"));
        }
        let period = i32::try_from(every.as_millis()).unwrap_or(i32::MAX).max(1);
        // Negative: relative to now, in 100 ns units [docs: `lpDueTime`].
        let due = -i64::from(period) * 10_000;
        // SAFETY: the handle is this timer's; `due` is a valid local for the call; no completion
        // routine and no wake from sleep.
        unsafe { SetWaitableTimer(self.handle.0, &raw const due, period, None, None, false) }
            .map_err(|e| to_io(&e))
    }

    /// Stops the timer. A signal it already gave stays until a wait takes it.
    pub(crate) fn stop(&self) -> io::Result<()> {
        // SAFETY: the handle is this timer's; no pointer is passed.
        unsafe { CancelWaitableTimer(self.handle.0) }.map_err(|e| to_io(&e))
    }

    /// The handle to wait on; it lives as long as this value.
    pub(crate) fn handle(&self) -> HANDLE {
        self.handle.0
    }

    /// Waits for the next signal. Tests only: the feed's fake keyboard ticks with the real
    /// timer.
    #[cfg(test)]
    pub(crate) fn wait(&self) -> io::Result<()> {
        // SAFETY: the handle is this timer's and lives through the wait.
        let ended = unsafe { WaitForSingleObject(self.handle.0, INFINITE) };
        if ended == WAIT_OBJECT_0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
}
