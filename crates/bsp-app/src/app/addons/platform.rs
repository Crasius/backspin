//! The Win32 side of the add-on host outside a view's section (`view::platform` holds those):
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
use std::os::windows::io::{AsRawHandle as _, OwnedHandle};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::IO::CancelSynchronousIo;

use crate::platform::event::{self, Reset};

/// The ready event of an add-on's control pipe (module doc).
pub struct Ready(OwnedHandle);

impl Ready {
    /// Creates the event of the pipe `pipe`, unset. Create it before the first look at the pipe:
    /// a program that serves later finds it, one that served earlier has its pipe there.
    pub fn of(pipe: &str) -> io::Result<Self> {
        let name = pipe.rsplit('\\').next().unwrap_or(pipe);
        event::event(&format!("Local\\{name}.ready"), Reset::Never).map(Self)
    }

    /// Blocks until the add-on's program serves its pipe, at most `limit`.
    pub fn wait(&self, limit: Option<Duration>) {
        // The next connect says whether the pipe is there, also after the limit.
        let _ready = event::wait(&self.0, limit);
    }

    /// Says the pipe is served, as an add-on's program does.
    #[cfg(test)]
    pub fn announce(&self) {
        event::set(&self.0);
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
