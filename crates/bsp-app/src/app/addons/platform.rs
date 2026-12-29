//! The Win32 side of a storage's pipes: the cancel of a data pipe read that hangs, and the event the
//! host sets once a storage's pipe is served.
//!
//! - **The cancel** (`CancelSynchronousIo`) ends a synchronous read or write a fetch thread waits
//!   in, so an add-on that holds a data pipe open and never answers costs the player a failed
//!   state, never a hang (`super::stream`, The deadline).
//! - **The ready event** ([`Ready`]) is a named event the app creates before it looks for a
//!   storage's pipe. The engine sets it once the pipe listens (`bsp_storage::program::serve`, which
//!   builds the same name), so a dial that waits for the host wakes then.
#![expect(unsafe_code, reason = "Win32 calls; each unsafe block makes one call")]

use std::io;
use std::os::windows::io::{AsRawHandle as _, OwnedHandle};
use std::thread::JoinHandle;
use std::time::Duration;

use windows_sys::Win32::System::IO::CancelSynchronousIo;

use crate::platform::event;

/// The ready event of an add-on's control pipe (module doc).
pub struct Ready(OwnedHandle);

impl Ready {
    /// Creates the event of the pipe `pipe`, unset. Create it before the first look at the pipe:
    /// a program that serves later finds it, one that served earlier has its pipe there.
    pub fn of(pipe: &str) -> io::Result<Self> {
        let name = pipe.rsplit('\\').next().unwrap_or(pipe);
        event::event(&format!("Local\\{name}.ready")).map(Self)
    }

    /// Blocks until the pipe is served, at most `limit`.
    pub fn wait(&self, limit: Duration) {
        // The next connect says whether the pipe is there, also after the limit.
        let _ready = event::wait(&self.0, Some(limit));
    }
}

/// Ends the synchronous I/O `thread` waits in, if any (module doc). A thread that waits in
/// none is left as it is.
pub fn cancel_io<T>(thread: &JoinHandle<T>) {
    // SAFETY: the handle belongs to the live `JoinHandle` for the length of the call; the call
    // only asks the kernel to end that thread's pending synchronous I/O.
    let _none_pending = unsafe { CancelSynchronousIo(thread.as_raw_handle()) };
}
