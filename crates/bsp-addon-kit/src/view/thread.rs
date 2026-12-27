//! The view thread of an add-on's program: it sleeps on the section's "a frame is in" event, runs
//! the view's pass on the newest frame-in, writes the paint list into the section's back buffer,
//! makes it the front and sets "a paint list is out".
//!
//! - **It never asks for a frame by itself.** A view that wants its next frame says so in its
//!   paint list, and the app sends the frame-in (`bsp_addon::paint`, `Next`), so animations run
//!   on the app's clock.
//! - **Another language, or news for the page**, changes what it shows without an input the app would
//!   send (a click's work goes on, a job ends):
//!   [`OpenView::draw_again`] runs the last frame-in once more, and the app shows the new list as
//!   any other.
//! - **It runs at normal priority**, the app's UI priority, while the add-on's work threads run
//!   below it (`crate::threads`): otherwise the view would starve exactly when a game runs.
//! - **A panic in view code** ends this thread only; the app sees no paint list and shows the
//!   view's error state after its own bound. The add-on answers the next `OpenView` again.
//! - **The end.** [`OpenView::close`] sets the stop flag, then wakes the thread through the frame
//!   event, and the thread ends, unmapping the section. An app that died sends no `CloseView`: the
//!   control pipe tells that it left (`bsp_ipc::FromClient::Gone`), and the front closes its views.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use bsp_addon::frame::Anchor;
use bsp_addon::paint::{self, MAX_LIST};
use bsp_addon::section::{self, Shared};

use super::Runner;
use crate::platform::section::{Section, Waker};

/// What draws one anchor of a view in a pass.
pub type Draw = Box<dyn FnMut(&mut egui::Ui, &Anchor) + Send>;

/// A view that runs on its thread (module doc).
pub struct OpenView {
    asks: Arc<Asks>,
    waker: Waker,
    thread: JoinHandle<()>,
}

/// What the add-on asks of a view's thread, each before a wake.
#[derive(Default)]
struct Asks {
    stop: AtomicBool,
    draw_again: AtomicBool,
}

impl OpenView {
    /// Opens the section the app created for `token` and runs the view `draw` on a thread
    /// named `name`, on a context dressed as the app's ([`super::dressed`]). Fails when the
    /// section or its events do not open: the app sends `ViewFailed` then.
    pub fn open(token: &str, name: String, mut draw: Draw) -> io::Result<Self> {
        let asks = Arc::new(Asks::default());
        let asked = Arc::clone(&asks);
        let token = token.to_owned();
        // The mapping is the thread's own (it is not `Send`), so the thread opens it and says
        // how that went before it runs.
        let (opened, open_result) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new().name(name).spawn(move || {
            let shared = Section::open(&token).and_then(|shared| Ok((shared.waker()?, shared)));
            let (waker, shared) = match shared {
                Ok(shared) => shared,
                Err(error) => {
                    let _caller_gone = opened.send(Err(error));
                    return;
                }
            };
            if opened.send(Ok(waker)).is_ok() {
                run(&shared, &asked, &mut *draw);
            }
        })?;
        let opened = open_result.recv().unwrap_or_else(|_| Err(io::Error::other("no view thread")));
        opened.map(|waker| Self { asks, waker, thread })
    }

    /// Draws the last frame-in once more (module doc, Another language).
    pub fn draw_again(&self) {
        self.asks.draw_again.store(true, Ordering::Release);
        self.waker.wake();
    }

    /// Whether the thread still runs: false after a panic in view code.
    pub fn runs(&self) -> bool {
        !self.thread.is_finished()
    }

    /// Ends the view and waits for its thread, at most for the pass it is in.
    pub fn close(self) {
        self.asks.stop.store(true, Ordering::Release);
        self.waker.wake();
        if self.thread.join().is_err() {
            tracing::warn!("a view's thread ended in a panic");
        }
    }
}

/// The frames-in a view's thread read.
#[derive(Default)]
struct Frames {
    /// The sequence of the last one.
    read: u64,
    last: Vec<u8>,
    /// Where the next one is copied to, so a failed copy leaves `last` whole.
    newer: Vec<u8>,
}

impl Frames {
    /// The frame-in to run after a wake: a newer one, or the last once more when the add-on asked
    /// for it (`again`).
    fn next(&mut self, shared: &impl Shared, again: bool) -> Option<&[u8]> {
        if let Some(sequence) = section::read_frame(shared, self.read, &mut self.newer) {
            self.read = sequence;
            std::mem::swap(&mut self.last, &mut self.newer);
            return Some(&self.last);
        }
        (again && !self.last.is_empty()).then_some(self.last.as_slice())
    }
}

/// The thread's loop (module doc).
fn run(shared: &Section, asks: &Asks, draw: &mut dyn FnMut(&mut egui::Ui, &Anchor)) {
    let mut runner = Runner::new(super::dressed());
    let (mut frames, mut list) = (Frames::default(), vec![0_u8; MAX_LIST]);
    while shared.wait_frame() && !asks.stop.load(Ordering::Acquire) {
        let again = asks.draw_again.swap(false, Ordering::AcqRel);
        let Some(frame_in) = frames.next(shared, again) else { continue };
        // A frame-in that is none, or a list above the cap: the view shows nothing new.
        let Ok(len) = runner.run(frame_in, &mut list, draw) else { continue };
        let written = list.get(..len).unwrap_or_default();
        if let Ok(head) = paint::head(written)
            && section::write_paint(shared, head.serial, written)
        {
            shared.signal_paint();
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_addon::section::{Local, write_frame};

    use super::Frames;

    #[test]
    fn the_last_frame_runs_again_only_when_the_add_on_asks() {
        let (shared, mut frames) = (Local::new(), Frames::default());
        assert_eq!(frames.next(&shared, true), None, "the app sent none yet");
        assert!(write_frame(&shared, b"one"));
        assert_eq!(frames.next(&shared, false), Some(&b"one"[..]));
        assert_eq!(frames.next(&shared, false), None, "a wake with nothing new");
        assert_eq!(frames.next(&shared, true), Some(&b"one"[..]), "another language");
        assert!(write_frame(&shared, b"two"));
        assert_eq!(frames.next(&shared, true), Some(&b"two"[..]), "the newer one stands for both");
    }
}
