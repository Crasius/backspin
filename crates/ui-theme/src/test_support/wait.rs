//! Waiting in a UI test without a clock as the logic: [`Wakes`] turns every repaint request of
//! a context (a worker's result, the link's news, the frame's own wish for another) and every
//! wake a test's stand-in sends into one event to block on, and [`Watchdog`] is the only bound
//! of such a wait, a hang guard that fails the test and never decides a pass.
//!
//! A frame runs because something asked for one, as in the app's own event loop: a test steps
//! the harness, then [`Wakes::wait`]s for the next request, and a request that came while the
//! frame ran counts (it may be the frame's own). Drain before the step ([`Wakes::drain`]), so a
//! request the step serves is not counted twice.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use egui::Context;

/// The most one look of a [`Watchdog`] counts: far above a frame here.
pub const WATCHDOG_LOOK: Duration = Duration::from_millis(250);

/// The hang guard of a wait. It counts only the time it sees the test run, at most
/// [`WATCHDOG_LOOK`] between two looks, so a pause of the whole process is no hang: a resource
/// guard suspends a test run for about 11 s at a time while a game runs, and a wall-clock deadline
/// would fire on the first look after such a pause.
pub struct Watchdog {
    left: Duration,
    last: Instant,
}

impl Watchdog {
    pub fn new(budget: Duration) -> Self {
        #[expect(clippy::disallowed_methods, reason = "the hang guard of a test driver")]
        let last = Instant::now();
        Self { left: budget, last }
    }

    /// Whether the budget is used up, counting the time since the last look.
    pub fn expired(&mut self) -> bool {
        #[expect(clippy::disallowed_methods, reason = "the hang guard of a test driver")]
        let now = Instant::now();
        let seen = now.saturating_duration_since(self.last);
        self.last = now;
        self.count(seen)
    }

    /// Counts a look `seen` after the one before it; whether the budget is used up.
    fn count(&mut self, seen: Duration) -> bool {
        self.left = self.left.saturating_sub(seen.min(WATCHDOG_LOOK));
        self.left.is_zero()
    }
}

/// Calls `wake` for each request of `ctx` for a frame at once, and `later` (when given) for
/// each request for a frame later (a toast's or a tooltip's time, a caret's blink). The later
/// kind wakes no wait: the harness's clock is its input time, a step a frame, so such a frame is
/// one the test steps to once nothing else runs; a wake for it would run frames, and the
/// harness's time with them, while a worker's result is still on its way.
pub fn tap(ctx: &Context, wake: Wake, later: Option<Wake>) {
    ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            wake();
        } else if let Some(later) = &later {
            later();
        }
    });
}

/// A wake a test's stand-in sends (a fake recorder took a command, a stand-in add-on answered).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The repaint requests of one context, and the wakes of a test's stand-ins, as one queue.
pub struct Wakes {
    sender: Arc<Mutex<Sender<()>>>,
    queue: Receiver<()>,
}

impl Wakes {
    /// Taps `ctx`'s repaint requests (it takes the context's one callback; a test that needs
    /// the requests for itself chains them through [`Self::wake`]).
    pub fn install(ctx: &Context) -> Self {
        let wakes = Self::new();
        tap(ctx, wakes.wake(), None);
        wakes
    }

    /// A queue no context feeds yet.
    pub fn new() -> Self {
        let (sender, queue) = mpsc::channel();
        Self { sender: Arc::new(Mutex::new(sender)), queue }
    }

    /// A wake into this queue, for a stand-in on another thread.
    pub fn wake(&self) -> Wake {
        let sender = Arc::clone(&self.sender);
        Arc::new(move || {
            // Fails only once the test dropped the queue; then nobody waits any more.
            let _test_ended = sender.lock().unwrap_or_else(PoisonError::into_inner).send(());
        })
    }

    /// Forgets the wakes so far: the step that follows serves them.
    pub fn drain(&self) {
        while self.queue.try_recv().is_ok() {}
    }

    /// Takes one wake that arrived while the frame ran, if any.
    pub fn take_pending(&self) -> bool {
        self.queue.try_recv().is_ok()
    }

    /// Blocks until the next wake; false when `watchdog` ran out first (the caller fails the
    /// test and says what it waited for). A wake that came since the last [`Self::drain`]
    /// returns at once.
    pub fn wait(&self, watchdog: &mut Watchdog) -> bool {
        loop {
            match self.queue.recv_timeout(WATCHDOG_LOOK) {
                Ok(()) => return true,
                Err(RecvTimeoutError::Timeout) if !watchdog.expired() => {}
                Err(_) => return false,
            }
        }
    }
}

impl Default for Wakes {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{WATCHDOG_LOOK, Wakes, Watchdog};

    /// A pause of the whole process is no hang: the resource guard suspends a test run for about 11
    /// s at a time while a game runs, longer than the whole budget.
    #[test]
    fn a_pause_of_the_process_counts_as_one_look_of_the_watchdog() {
        let mut watchdog = Watchdog::new(WATCHDOG_LOOK * 3);
        assert!(!watchdog.count(Duration::from_secs(11)), "a pause counts as one look at most");
        assert!(!watchdog.count(Duration::from_secs(11)), "and so does the next");
        assert!(watchdog.count(WATCHDOG_LOOK), "the time the test runs uses the rest up");
    }

    #[test]
    fn a_repaint_request_from_another_thread_ends_the_wait() {
        let ctx = egui::Context::default();
        let wakes = Wakes::install(&ctx);
        wakes.drain();
        let worker = std::thread::spawn(move || ctx.request_repaint());
        assert!(wakes.wait(&mut Watchdog::new(Duration::from_secs(60))), "the request woke it");
        worker.join().expect("the requesting thread ends");
    }
}
