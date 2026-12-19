//! The Win32 auto-reset events NVENC signals when an asynchronous encode finishes. One per output
//! slot plus one for the end-of-stream flush; each is created once at open, never per frame.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::error::EncodeError;

/// An owned event handle, closed on drop.
#[derive(Debug)]
pub(super) struct CompletionEvent {
    handle: HANDLE,
}

impl CompletionEvent {
    pub(super) fn new() -> Result<Self, EncodeError> {
        // SAFETY: no security attributes and no name; auto-reset, initially not signalled. The
        // returned handle is owned by `Self` and closed exactly once in `drop`.
        let handle = unsafe { CreateEventW(None, false, false, None) }
            .map_err(|e| EncodeError::Win32 { call: "CreateEventW", detail: e.message() })?;
        Ok(Self { handle })
    }

    /// The raw handle NVENC takes as `completionEvent`.
    pub(super) fn as_raw(&self) -> *mut c_void {
        self.handle.0
    }

    /// Waits up to `millis` (0 polls) for the event; `true` when it was signalled, which also
    /// resets it.
    pub(super) fn wait(&self, millis: u32) -> Result<bool, EncodeError> {
        // SAFETY: `self.handle` is a live event handle owned by `self`.
        let result = unsafe { WaitForSingleObject(self.handle, millis) };
        match result {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            other => Err(EncodeError::Win32 {
                call: "WaitForSingleObject",
                detail: format!("wait result {:#x}", other.0),
            }),
        }
    }
}

impl Drop for CompletionEvent {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateEventW and is closed only here.
        let closed = unsafe { CloseHandle(self.handle) };
        // A failed close of our own event leaks one handle; there is nothing else to do in drop.
        let _leaked_on_failure = closed;
    }
}
