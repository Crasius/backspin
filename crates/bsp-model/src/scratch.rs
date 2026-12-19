//! A test process's word that its files are scratch (feature `test-support`; rule `testing`,
//! Scratch files).
//!
//! The writers that flush a file to the disk before they call it written (`bsp_store::atomic`
//! and `bsp_media`'s direct clip writer) ask [`is_declared`] first, in test builds only. A test
//! whose files live in a temp folder it removes calls [`declare`] once, and those writers leave
//! the flush out. The bytes, the temp file and the rename stay the same; only `FlushFileBuffers`
//! goes, which waits for the drive and nothing else. Why: the flushes of the tests that run side
//! by side queue on the one drive, so a test that saves a few clips took over a second in the
//! check \[measured with all tests, 25 at once: 36 tests over a second with the
//! flush, 18 without\].
//!
//! Each test runs in a process of its own (rule `rust-build`, The check), so one test's word
//! reaches no other. A test that races two writers against each other never gives it: the flush
//! is part of the timing it proves (rule `testing`, OS-bound tests).

use std::sync::atomic::{AtomicBool, Ordering};

static DECLARED: AtomicBool = AtomicBool::new(false);

/// Says that every file this process writes is a test's scratch (module doc).
pub fn declare() {
    DECLARED.store(true, Ordering::Relaxed);
}

/// Whether this process called [`declare`].
pub fn is_declared() -> bool {
    DECLARED.load(Ordering::Relaxed)
}
