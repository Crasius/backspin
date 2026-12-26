//! Win32 events the app shares by name with another process: the add-on ready event and a view's
//! events (`crate::app` `addons`), and the event a second start waits on
//! (`crate::second_start`). Whichever side comes first creates one, the other opens it.
#![expect(unsafe_code, reason = "Win32 event calls; each unsafe block makes one call")]

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle as _, OwnedHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::{
    CREATE_EVENT_MANUAL_RESET, CreateEventExW, CreateEventW, INFINITE, ResetEvent,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForSingleObject,
};

/// `text` as a NUL-terminated UTF-16 string for a `PCWSTR` parameter.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call that returned `handle` just created or opened it and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// What ends the signal of an [`event`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    /// The wait it ends.
    Auto,
    /// Only [`clear`]: once set it stays set.
    Never,
}

/// The event `name`, created unset or opened as it stands when it exists.
pub fn event(name: &str, reset: Reset) -> io::Result<OwnedHandle> {
    let name = wide(name);
    let stays = i32::from(reset == Reset::Never);
    // SAFETY: the name is NUL-terminated and outlives the call; no security attributes; an
    // event that starts unset.
    owned(unsafe { CreateEventW(std::ptr::null(), stays, 0, name.as_ptr()) })
}

/// The event `name` as [`event`] with [`Reset::Never`], for [`wait`] only: opening it asks for no
/// right to set it, which an instance that runs elevated may not grant.
pub fn waited(name: &str) -> io::Result<OwnedHandle> {
    let name = wide(name);
    // SAFETY: as in `event`.
    owned(unsafe {
        CreateEventExW(
            std::ptr::null(),
            name.as_ptr(),
            CREATE_EVENT_MANUAL_RESET,
            SYNCHRONIZATION_SYNCHRONIZE,
        )
    })
}

pub fn set(event: &OwnedHandle) {
    // SAFETY: `event` is a live event handle its owner holds for the call.
    let _set = unsafe { SetEvent(event.as_raw_handle()) };
}

pub fn clear(event: &OwnedHandle) {
    // SAFETY: as in `set`.
    let _cleared = unsafe { ResetEvent(event.as_raw_handle()) };
}

/// Blocks until `event` is set, or a process ended, at most `limit` (none: without end); whether
/// it was.
pub fn wait(event: &impl AsRawHandle, limit: Option<Duration>) -> bool {
    let ms = limit.map_or(INFINITE, |limit| u32::try_from(limit.as_millis()).unwrap_or(INFINITE));
    // SAFETY: `event` owns its live handle and is borrowed for the call.
    unsafe { WaitForSingleObject(event.as_raw_handle(), ms) == 0 }
}
