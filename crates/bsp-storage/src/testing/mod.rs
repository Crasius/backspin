//! What stands in for the other programs in a test: the recorder at its pipe ([`Recorder`]) and its
//! program that writes videos ([`FakeWorker`]).

mod platform;
mod recorder;
mod worker;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use platform::await_files;
pub use recorder::{Recorder, in_game};
pub use worker::{FakeWorker, STRIP, Work};

/// Why an `expect` here cannot fail in a sound test.
const OWN: &str = "the test's own files, pipes and names are sound";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
