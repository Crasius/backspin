//! How a reader hears that the library changed: an event of the session per reader, which whoever
//! wrote a step sets (`super`, Steps).
//!
//! It is a hint and says nothing but "look": what changed stands in the catalogue. So a reader
//! makes its bell before its first reading and reads from its mark each time it wakes, and any
//! number of steps between two of its readings wake it once. A writer that dies between its step
//! and the bell leaves the reader asleep until the next one rings; every look rings, so that is the
//! next time the app gets the focus at the latest, and a reader that is asked reads from its mark
//! before it answers.

use std::io;
use std::path::Path;

use super::database;
use crate::platform::{End, NamedEvent, set_named};

/// Who follows the library while it runs. Everybody else reads the catalogue when it needs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    App,
    Host,
}

impl Reader {
    const ALL: [Self; 2] = [Self::App, Self::Host];

    /// The event of this reader of the catalogue at `file`.
    fn event(self, file: &Path) -> String {
        let own = match self {
            Self::App => "app",
            Self::Host => "host",
        };
        format!(r"Local\Backspin-Library.{:016x}.{own}", database::key(file))
    }
}

/// A reader's bell (module doc).
#[derive(Debug)]
pub struct Bell {
    event: NamedEvent,
    end: End,
}

impl Bell {
    /// The bell of `reader` of the catalogue at `file`.
    pub(super) fn of(reader: Reader, file: &Path) -> io::Result<Self> {
        Ok(Self { event: NamedEvent::make(&reader.event(file))?, end: End::new()? })
    }

    /// Blocks until somebody rang since the last wait; false once the bell is [`Self::silence`]d.
    pub fn wait(&self) -> io::Result<bool> {
        self.event.wait_until(&self.end)
    }

    /// Ends the wait for good. A ring that comes now is the next reader's.
    pub fn silence(&self) {
        self.end.come();
    }

    /// Whether somebody rang since the last wait.
    #[cfg(test)]
    pub(super) fn has_rung(&self) -> bool {
        self.event.is_set()
    }
}

/// Wakes every reader of the catalogue at `file`.
pub(super) fn ring(file: &Path) {
    for reader in Reader::ALL {
        set_named(&reader.event(file));
    }
}
