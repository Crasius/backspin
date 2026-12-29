//! The thread that counts while a call runs, and only then.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, Thread};

use crate::TICK;

/// Ticks while at least one [`Running`] lives. Its thread starts with the first clock and stays
/// parked between calls; it is made once per engine and ends with the process.
#[derive(Clone)]
pub(crate) struct Clock {
    calls: Arc<AtomicUsize>,
    thread: Option<Thread>,
}

/// A call that runs.
pub(crate) struct Running(Arc<AtomicUsize>);

impl Clock {
    pub(crate) fn new(tick: impl Fn() + Send + 'static) -> Self {
        let calls = Arc::new(AtomicUsize::new(0));
        let own = Arc::clone(&calls);
        let run = move || {
            loop {
                if own.load(Ordering::SeqCst) == 0 {
                    // The call that comes next unparks; one that came just now left a token.
                    thread::park();
                } else {
                    thread::park_timeout(TICK);
                }
                tick();
            }
        };
        let thread = thread::Builder::new().name("bsp-wasm-clock".into()).stack_size(64 * 1024);
        // Without the thread nothing ends a call that hangs, which is no reason to run nothing.
        let thread = match thread.spawn(run) {
            Ok(own) => Some(own.thread().clone()),
            Err(error) => {
                tracing::error!(%error, "no clock: an add-on that hangs will not be ended");
                None
            }
        };
        Self { calls, thread }
    }

    pub(crate) fn enter(&self) -> Running {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0
            && let Some(thread) = &self.thread
        {
            thread.unpark();
        }
        Running(Arc::clone(&self.calls))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
