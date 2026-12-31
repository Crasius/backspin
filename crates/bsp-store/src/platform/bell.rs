//! A named event one process waits on and every other may set (`crate::library::catalogue::Bell`).
//! It resets itself when the waiter wakes, and set twice before that it wakes the waiter once. And
//! the event that ends such a wait for good ([`End`]).

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};

use windows::Win32::Foundation::{HANDLE, WAIT_EVENT, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForMultipleObjects,
};
use windows::core::{HSTRING, PCWSTR};

/// The event as its waiter holds it.
#[derive(Debug)]
pub(crate) struct NamedEvent(OwnedHandle);

impl NamedEvent {
    /// Makes the event `name` in the session, not set; one that is there is opened as it is.
    pub(crate) fn make(name: &str) -> io::Result<Self> {
        let name = HSTRING::from(name);
        // SAFETY: the name is a valid null-terminated wide string that outlives the call; default
        // security, an event that resets itself and starts unset.
        let own = unsafe { CreateEventW(None, false, false, &name) };
        own.map(|own| Self(owned(own))).map_err(|error| super::to_io(&error))
    }

    /// Blocks until the event is set, and resets it, or until `end`, which it leaves as it is;
    /// whether it was the event.
    pub(crate) fn wait_until(&self, end: &End) -> io::Result<bool> {
        let both = [HANDLE(end.0.as_raw_handle()), HANDLE(self.0.as_raw_handle())];
        // SAFETY: both handles are open for the call, their owners are borrowed. With both set
        // the first one counts, and the second stays set.
        match unsafe { WaitForMultipleObjects(&both, false, INFINITE) } {
            WAIT_OBJECT_0 => Ok(false),
            WAIT_EVENT(1) => Ok(true),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Whether the event is set, and resets it.
    #[cfg(test)]
    pub(crate) fn is_set(&self) -> bool {
        use windows::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: the handle is this value's own, open until it drops.
        unsafe { WaitForSingleObject(HANDLE(self.0.as_raw_handle()), 0) == WAIT_OBJECT_0 }
    }
}

/// The end of a wait, for good: nothing resets it.
#[derive(Debug)]
pub(crate) struct End(OwnedHandle);

impl End {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: no name and default security, an event that stays set and starts unset.
        let own = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };
        own.map(|own| Self(owned(own))).map_err(|error| super::to_io(&error))
    }

    pub(crate) fn come(&self) {
        set(&self.0);
    }
}

/// Sets the event `name`; without one nobody waits, and nothing happens.
pub(crate) fn set_named(name: &str) {
    let name = HSTRING::from(name);
    // SAFETY: as in `make`; the handle asks for the right to set the event and no other.
    if let Ok(own) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &name) } {
        set(&owned(own));
    }
}

fn set(own: &OwnedHandle) {
    // SAFETY: `own` is an open event its owner holds for the call. It fails for no open event with
    // the right to set it.
    let _set = unsafe { SetEvent(HANDLE(own.as_raw_handle())) };
}

fn owned(own: HANDLE) -> OwnedHandle {
    // SAFETY: the call that returned the handle just made or opened it, and nothing else owns it.
    unsafe { OwnedHandle::from_raw_handle(own.0) }
}
