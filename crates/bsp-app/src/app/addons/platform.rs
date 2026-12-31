//! The Win32 side of a storage's pipe: the event the host sets once the pipe is served.
//!
//! [`Ready`] is a named event the app creates before it looks for a storage's pipe. The engine sets
//! it once the pipe listens (`bsp_storage::program::serve`, which builds the same name), so a dial
//! that waits for the host wakes then.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::time::Duration;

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
