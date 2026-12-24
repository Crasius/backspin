//! Test support shared by the workspace's tests (rule `testing`).
//!
//! - [`CountingAllocator`] and [`count_allocations`]: the allocation-free steady-state tests of
//!   RS-ENG-02. A test binary installs the allocator with `#[global_allocator]`; it never ships.
//! - [`Watchdog`]: aborts a hung test after a deadline instead of blocking the run forever.
//! - [`pattern`]: the pattern window of the end-to-end check (rule `testing`, End to end), its
//!   counter code and the test device.
//! - [`cpu`]: busy CPU load pinned to chosen processors and the recorder's process placement,
//!   for the end-to-end check under load (rule `pipeline`, PL-07).
//! - [`gpu`]: a game-like GPU load that counts its own frame rate and frame times, and a
//!   process's GPU running time and submissions, for the end-to-end check next to a GPU load
//!   (rule `pipeline`, PL-07), and the process's dedicated GPU memory.

pub mod cpu;
pub mod gpu;
pub mod pattern;
mod platform;

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

pub use platform::counting_alloc::{CountingAllocator, count_allocations};

/// The most one look of a [`Watchdog`] counts.
const LOOK: Duration = Duration::from_secs(1);

/// Aborts the process when it is not dropped within its deadline. Hold it for the length of a
/// test that drives threads: a deadlock then fails the run with the test's name instead of
/// hanging it. It counts the looks it gets to take, not the time that passed: the resource guard
/// suspends a whole run for minutes, which counts as one look and is no hang.
pub struct Watchdog {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    pub fn new(name: &'static str, deadline: Duration) -> Self {
        let (stop, wait) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let mut left = deadline;
            while !left.is_zero() {
                let look = left.min(LOOK);
                let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(look) else { return };
                left -= look;
            }
            #[expect(
                clippy::print_stderr,
                reason = "the only report a test aborted by the watchdog gets"
            )]
            {
                eprintln!("watchdog: test '{name}' exceeded {deadline:?}; aborting");
            }
            std::process::abort();
        });
        Self { stop: Some(stop), thread: Some(thread) }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        // The send fails only when the watchdog thread already ended, which it does only after
        // the stop message or an abort; either way there is nothing to report.
        if let Some(stop) = self.stop.take()
            && stop.send(()).is_err()
        {
            return;
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            std::process::abort();
        }
    }
}
