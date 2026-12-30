//! What the transfers of a process hold of files in memory at once ([`Memory`], [`HELD`]): a part whose
//! sum has to be known before it goes (`super::stored`), and a file beside a video on its way
//! (`super::small`). A part that is read as it goes out needs none of it: its bytes are in the buffers of
//! its connection.
//!
//! Whoever wants more than is free waits, and everybody who comes later waits behind them, so a large one
//! gets its turn. One that is larger than all of it goes alone.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use crate::wait::Wait;

/// The memory for files of this process (module doc; our own): eight parts of a usual length.
pub static HELD: Memory = Memory::of(128 << 20);

/// Bytes that may be held at once (module doc).
#[derive(Debug)]
pub struct Memory {
    all: u64,
    taken: Mutex<u64>,
    freed: Condvar,
    /// Held by the one whose turn it is.
    turn: Mutex<()>,
}

impl Memory {
    pub const fn of(all: u64) -> Self {
        Self { all, taken: Mutex::new(0), freed: Condvar::new(), turn: Mutex::new(()) }
    }

    fn taken(&self) -> MutexGuard<'_, u64> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `len` bytes, once so many are free; `None` when `wait` says stop. Whoever stops one that waits
    /// calls [`Self::wake`] after it.
    pub fn take(&self, wait: &dyn Wait, len: u64) -> Option<Holding<'_>> {
        let len = len.min(self.all);
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let is_full = |taken: &mut u64| *taken + len > self.all && !wait.stopped();
        let taken = self.freed.wait_while(self.taken(), is_full);
        let mut taken = taken.unwrap_or_else(PoisonError::into_inner);
        if wait.stopped() {
            return None;
        }
        *taken += len;
        Some(Holding { memory: self, len })
    }

    /// Makes whoever waits look at its stop now.
    pub fn wake(&self) {
        let _held = self.taken();
        self.freed.notify_all();
    }
}

/// Bytes that are held; dropping it frees them.
#[derive(Debug)]
pub struct Holding<'a> {
    memory: &'a Memory,
    len: u64,
}

impl Drop for Holding<'_> {
    fn drop(&mut self) {
        *self.memory.taken() -= self.len;
        self.memory.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, Mutex};

    use bsp_model::time::{TimeSpan, Timestamp};

    use super::*;
    use crate::wait::StopSignal;

    /// A stop that tells when it was looked at: by one that is about to wait, or that is through.
    struct Looks(StopSignal, Mutex<Option<Sender<()>>>);

    impl Wait for Looks {
        fn wait(&self, from: Timestamp, span: TimeSpan) -> bool {
            self.0.wait(from, span)
        }

        fn stopped(&self) -> bool {
            if let Some(tells) = self.1.lock().unwrap().take() {
                tells.send(()).unwrap();
            }
            self.0.stopped()
        }
    }

    /// Regression: a hundred clips with a long input track each were in memory at once.
    #[test]
    fn no_more_is_held_than_there_is_and_a_large_one_goes_alone() {
        let memory = Arc::new(Memory::of(100));
        let stop = Arc::new(Looks(StopSignal::new(), Mutex::default()));
        let first = memory.take(&*stop, 60).unwrap();
        let (tells, told) = mpsc::channel();
        // Comes back once the thread looked, so what it wants was held against what is free.
        let take = |len: u64| {
            let (looks, looked) = mpsc::channel();
            *stop.1.lock().unwrap() = Some(looks);
            let (memory, stop, tells) = (Arc::clone(&memory), Arc::clone(&stop), tells.clone());
            let thread = std::thread::spawn(move || {
                let held = memory.take(&*stop, len);
                tells.send(held.map(|_held| *memory.taken())).unwrap();
            });
            looked.recv().unwrap();
            thread
        };
        let large = take(1_000);
        drop(first);
        assert_eq!(told.recv().unwrap(), Some(100));
        large.join().unwrap();
        let all = memory.take(&*stop, 100).unwrap();
        let waits = take(1);
        stop.0.stop();
        memory.wake();
        assert_eq!(told.recv().unwrap(), None, "a stop ends the wait");
        waits.join().unwrap();
        drop(all);
        assert_eq!(*memory.taken(), 0);
    }
}
