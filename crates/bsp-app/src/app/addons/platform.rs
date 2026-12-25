//! The Win32 calls of the add-on host outside a view's section (`view::platform` holds those):
//! the random token that names a view's section, the cancel of a data pipe read that hangs, and
//! the event an add-on's program sets once it serves its pipe.
//! The tests' stand-in add-on serves its data pipes with `bsp_ipc::data`, as the kit does.
//!
//! - **The token** is 128 bits from the system's preferred generator (`BCryptGenRandom` with
//!   `BCRYPT_USE_SYSTEM_PREFERRED_RNG`), so no other program of the session guesses the name of
//!   a section it was not told.
//! - **The cancel** (`CancelSynchronousIo`) ends a synchronous read or write a fetch thread waits
//!   in, so an add-on that holds a data pipe open and never answers costs the player a failed
//!   state, never a hang (`super::stream`, The deadline).
//! - **The ready event** ([`Ready`]) is a named event the app creates before it looks for an
//!   add-on's pipe. The add-on's program sets it once its pipe listens
//!   (`bsp_addon_kit::program::serve`, which builds the same name), so a dial that waits for a
//!   program that starts wakes then.
#![expect(unsafe_code, reason = "Win32 calls; each unsafe block makes one call")]

use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::IO::CancelSynchronousIo;
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForSingleObject,
};

pub(super) fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(super) fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call that returned `handle` just created or opened it and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// What ends the signal of an [`event`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reset {
    /// The wait it ends.
    Auto,
    /// Nothing: once set it stays set.
    Never,
}

/// The event `name`, created unset or opened when it exists.
pub(super) fn event(name: &str, reset: Reset) -> io::Result<OwnedHandle> {
    let name = wide(name);
    let stays = i32::from(reset == Reset::Never);
    // SAFETY: the name is NUL-terminated and outlives the call; no security attributes; an
    // event that starts unset.
    owned(unsafe { CreateEventW(std::ptr::null(), stays, 0, name.as_ptr()) })
}

pub(super) fn set(event: &OwnedHandle) {
    // SAFETY: `event` is a live event handle its owner holds for the call.
    let _set = unsafe { SetEvent(event.as_raw_handle()) };
}

/// Blocks until `event` is set, at most `limit` (none: without end); whether it was.
pub(super) fn wait(event: &OwnedHandle, limit: Option<Duration>) -> bool {
    let ms = limit.map_or(INFINITE, |limit| u32::try_from(limit.as_millis()).unwrap_or(INFINITE));
    // SAFETY: `event` is a live event handle its owner holds for the call.
    unsafe { WaitForSingleObject(event.as_raw_handle(), ms) == 0 }
}

/// The ready event of an add-on's control pipe (module doc).
pub struct Ready(OwnedHandle);

impl Ready {
    /// Creates the event of the pipe `pipe`, unset. Create it before the first look at the pipe:
    /// a program that serves later finds it, one that served earlier has its pipe there.
    pub fn of(pipe: &str) -> io::Result<Self> {
        let name = pipe.rsplit('\\').next().unwrap_or(pipe);
        event(&format!("Local\\{name}.ready"), Reset::Never).map(Self)
    }

    /// Blocks until the add-on's program serves its pipe, at most `limit`.
    pub fn wait(&self, limit: Option<Duration>) {
        // The next connect says whether the pipe is there, also after the limit.
        let _ready = wait(&self.0, limit);
    }

    /// Says the pipe is served, as an add-on's program does.
    #[cfg(test)]
    pub fn announce(&self) {
        set(&self.0);
    }
}

/// 32 hex digits from the system's random generator (module doc).
pub fn random_token() -> io::Result<String> {
    let mut bytes = [0_u8; 16];
    let len = u32::try_from(bytes.len()).unwrap_or(16);
    // SAFETY: `bytes` is a live buffer of `len` bytes; no algorithm handle is passed, which the
    // flag allows.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            len,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(io::Error::other(format!("BCryptGenRandom failed: {status:#x}")));
    }
    Ok(bytes.iter().fold(String::with_capacity(32), |mut token, byte| {
        use std::fmt::Write as _;
        // Writing into a String cannot fail.
        let _infallible = write!(token, "{byte:02x}");
        token
    }))
}

/// Ends the synchronous I/O `thread` waits in, if any (module doc). A thread that waits in
/// none is left as it is.
pub fn cancel_io<T>(thread: &JoinHandle<T>) {
    // SAFETY: the handle belongs to the live `JoinHandle` for the length of the call; the call
    // only asks the kernel to end that thread's pending synchronous I/O.
    let _none_pending = unsafe { CancelSynchronousIo(thread.as_raw_handle()) };
}
