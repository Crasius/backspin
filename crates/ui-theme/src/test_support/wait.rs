//! Waiting in a UI test without a clock as the logic: [`Wakes`] turns every repaint request of
//! a context (a worker's result, the link's news, the frame's own wish for another) and every
//! wake a test's stand-in sends into one event to block on. A wait has no bound: nextest ends a
//! hung test (`.config/nextest.toml`).
//!
//! A frame runs because something asked for one, as in the app's own event loop: a test steps
//! the harness, then blocks on [`Wakes::next`], and a request that came while the
//! frame ran counts (it may be the frame's own). Drain before the step ([`Wakes::drain`]), so a
//! request the step serves is not counted twice.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use egui::{Context, RequestRepaintInfo};

/// Calls `wake` for each request of `ctx` for a frame at once, and `later` (when given) for
/// each request for a frame later (a toast's or a tooltip's time, a caret's blink). The later
/// kind wakes no wait: the harness's clock is its input time, a step a frame, so such a frame is
/// one the test steps to once nothing else runs; a wake for it would run frames, and the
/// harness's time with them, while a worker's result is still on its way.
pub fn tap(ctx: &Context, wake: Wake, later: Option<Wake>) {
    ctx.set_request_repaint_callback(move |info| {
        if is_at_once(&info) {
            wake();
        } else if let Some(later) = &later {
            later();
        }
    });
}

/// Whether `info` asks for the next frame, not for a later one. A delay far below any screen's
/// frame counts: egui draws one frame for it, and two for a request without a delay.
pub fn is_at_once(info: &RequestRepaintInfo) -> bool {
    info.delay < Duration::from_millis(1)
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

    /// Blocks until the next wake. A wake that came since the last [`Self::drain`] returns at once.
    /// It has no bound: nextest ends a hung test (`.config/nextest.toml`).
    pub fn next(&self) {
        // The queue holds a sender of its own, so it never closes while the test waits.
        self.queue.recv().expect("the queue keeps its own sender");
    }
}

impl Default for Wakes {
    fn default() -> Self {
        Self::new()
    }
}
