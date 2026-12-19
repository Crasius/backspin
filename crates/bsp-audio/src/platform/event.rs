//! Win32 events: the WASAPI buffer-ready event and the capture thread's stop signal.

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_core::PCWSTR;

use super::os_error;
use crate::error::AudioError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reset {
    /// A wait consumes the signal (WASAPI's buffer event).
    Auto,
    /// The signal stays until the owner drops the event (the stop signal).
    Manual,
}

/// What ended a wait on two events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    First,
    Second,
    Timeout,
    Failed,
}

/// An owned Win32 event handle.
#[derive(Debug)]
pub(crate) struct Event(HANDLE);

// SAFETY: an event handle names a kernel object; any thread may set it or wait on it, and the
// handle is closed only by Drop, after every borrower is gone.
unsafe impl Send for Event {}
// SAFETY: as above; SetEvent and the waits are thread-safe kernel calls.
unsafe impl Sync for Event {}

impl Event {
    pub(crate) fn new(reset: Reset) -> Result<Self, AudioError> {
        // SAFETY: no security attributes, no name; the returned handle is owned by `Self`.
        let handle = unsafe { CreateEventW(None, reset == Reset::Manual, false, PCWSTR::null()) };
        handle.map(Self).map_err(os_error("CreateEventW"))
    }

    pub(crate) fn set(&self) {
        // SAFETY: the handle is a live event owned by `self`.
        if let Err(error) = unsafe { SetEvent(self.0) } {
            tracing::error!("SetEvent failed: {error}");
        }
    }

    /// Waits up to `timeout_ms`; `true` when the event was signalled.
    pub(crate) fn wait(&self, timeout_ms: u32) -> bool {
        // SAFETY: the handle is a live event owned by `self`.
        unsafe { WaitForSingleObject(self.0, timeout_ms) == WAIT_OBJECT_0 }
    }

    pub(super) fn handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by `self` and closed exactly once, here.
        if let Err(error) = unsafe { CloseHandle(self.0) } {
            tracing::error!("CloseHandle on an event failed: {error}");
        }
    }
}

/// Waits until either event is signalled or `timeout_ms` passed.
pub(crate) fn wait_either(first: &Event, second: &Event, timeout_ms: u32) -> Wake {
    let handles = [first.0, second.0];
    // SAFETY: both handles are live events borrowed for the length of the call.
    let result = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
    match result.0.wrapping_sub(WAIT_OBJECT_0.0) {
        0 => Wake::First,
        1 => Wake::Second,
        _ if result == WAIT_TIMEOUT => Wake::Timeout,
        _ => Wake::Failed,
    }
}
