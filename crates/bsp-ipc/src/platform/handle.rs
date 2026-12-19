//! Owned kernel handles and events, and the one wait the session loop blocks in.

use std::io;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PCWSTR;

use super::to_io;

/// A kernel handle closed on drop.
#[derive(Debug)]
pub(crate) struct OwnedHandle(HANDLE);

// SAFETY: a kernel handle is a process-wide value; Win32 allows any thread to use or close it.
unsafe impl Send for OwnedHandle {}
// SAFETY: the calls made through a shared handle here (SetEvent, waits, I/O on distinct
// OVERLAPPED structures) are thread-safe in Win32.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Takes ownership of a handle a Win32 call returned.
    pub(crate) fn new(raw: HANDLE) -> Self {
        Self(raw)
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // A failed close leaks one handle value; a destructor has no one to report it to.
        // SAFETY: the handle is owned by this value and closed exactly once, here.
        let _leaked_on_failure = unsafe { CloseHandle(self.0) };
    }
}

/// How an event returns to non-signalled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventReset {
    /// Stays signalled until [`Event::reset`] (stop flags, OVERLAPPED completion).
    Manual,
    /// Resets when one wait returns it (the "outbox has data" wake-up).
    Auto,
}

/// A Win32 event object.
#[derive(Debug)]
pub(crate) struct Event(OwnedHandle);

impl Event {
    pub(crate) fn new(reset: EventReset) -> io::Result<Self> {
        // SAFETY: an unnamed event with default security; no pointer is passed.
        let raw = unsafe { CreateEventW(None, reset == EventReset::Manual, false, PCWSTR::null()) }
            .map_err(|e| to_io(&e))?;
        Ok(Self(OwnedHandle::new(raw)))
    }

    pub(crate) fn set(&self) {
        // SetEvent fails only for an invalid handle, which an owned live event never is.
        // SAFETY: the handle is a live event owned by self.
        let _cannot_fail = unsafe { SetEvent(self.0.raw()) };
    }

    pub(crate) fn reset(&self) {
        // As for set: only an invalid handle fails.
        // SAFETY: the handle is a live event owned by self.
        let _cannot_fail = unsafe { ResetEvent(self.0.raw()) };
    }

    /// The event is signalled now (a wait with zero timeout; an auto-reset event resets).
    pub(crate) fn is_set(&self) -> bool {
        // SAFETY: the handle is a live event owned by self; a zero timeout never blocks.
        let state = unsafe { WaitForSingleObject(self.0.raw(), 0) };
        state == WAIT_OBJECT_0
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.0.raw()
    }
}

/// Blocks until one of at most four events is signalled and returns its index; the lowest
/// index wins when several are, so a stop event goes first.
pub(crate) fn wait_any(events: &[&Event]) -> io::Result<usize> {
    let mut handles = [HANDLE(std::ptr::null_mut()); 4];
    for (slot, event) in handles.iter_mut().zip(events) {
        *slot = event.raw();
    }
    let count = events.len().min(handles.len());
    let handles = handles.get(..count).unwrap_or_default();
    // SAFETY: every handle is a live event borrowed from the caller for the whole wait.
    let result = unsafe { WaitForMultipleObjects(handles, false, INFINITE) };
    if result == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    let index = result.0.wrapping_sub(WAIT_OBJECT_0.0);
    usize::try_from(index)
        .ok()
        .filter(|&i| i < count)
        .ok_or_else(|| io::Error::other(format!("unexpected wait result {}", result.0)))
}
