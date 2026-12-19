//! The view thread of an add-on's program: it sleeps on the section's "a frame is in" event, runs
//! the view's pass on the newest frame-in, writes the paint list into the section's back buffer,
//! makes it the front and sets "a paint list is out".
//!
//! - **It never asks for a frame by itself.** A view that wants its next frame says so in its
//!   paint list, and the app sends the frame-in (`bsp_addon::paint`, `Next`), so animations run
//!   on the app's clock.
//! - **It runs at normal priority**, the app's UI priority, while the add-on's work threads run
//!   below it (`crate::threads`): otherwise the view would starve exactly when a game runs.
//! - **A panic in view code** ends this thread only; the app sees no paint list and shows the
//!   view's error state after its own bound. The add-on answers the next `OpenView` again.
//! - **The end.** [`OpenView::close`] sets the stop flag; the thread looks at it, and asks the
//!   add-on whether the app that opened the view is still connected ([`Alive`]), at least every
//!   [`LOOK_MS`], and ends, unmapping the section. An app that died sends no `CloseView`.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use bsp_addon::frame::Anchor;
use bsp_addon::paint::{self, MAX_LIST};
use bsp_addon::section;

use super::Runner;
use crate::platform::section::Section;

/// How long the thread sleeps before it looks at the stop flag again (our own).
const LOOK_MS: u32 = 100;

/// What draws one anchor of a view in a pass.
pub type Draw = Box<dyn FnMut(&mut egui::Ui, &Anchor) + Send>;
/// Whether the app that opened the view is still there (module doc, The end).
pub type Alive = Box<dyn Fn() -> bool + Send>;

/// A view that runs on its thread (module doc).
pub struct OpenView {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl OpenView {
    /// Opens the section the app created for `token` and runs the view `draw` on a thread
    /// named `name`, on a context dressed as the app's ([`super::dressed`]). Fails when the
    /// section or its events do not open: the app sends `ViewFailed` then.
    pub fn open(token: &str, name: String, mut draw: Draw, alive: Alive) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let token = token.to_owned();
        // The mapping is the thread's own (it is not `Send`), so the thread opens it and says
        // how that went before it runs.
        let (opened, open_result) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new().name(name).spawn(move || {
            let shared = match Section::open(&token) {
                Ok(shared) => shared,
                Err(error) => {
                    let _caller_gone = opened.send(Err(error));
                    return;
                }
            };
            if opened.send(Ok(())).is_ok() {
                run(&shared, &stopped, &mut *draw, &*alive);
            }
        })?;
        let opened = open_result.recv().unwrap_or_else(|_| Err(io::Error::other("no view thread")));
        opened.map(|()| Self { stop, thread })
    }

    /// Whether the thread still runs: false after a panic in view code.
    pub fn runs(&self) -> bool {
        !self.thread.is_finished()
    }

    /// Ends the view and waits for its thread, at most one look's time.
    pub fn close(self) {
        self.stop.store(true, Ordering::Release);
        if self.thread.join().is_err() {
            tracing::warn!("a view's thread ended in a panic");
        }
    }
}

/// The thread's loop (module doc).
fn run(
    shared: &Section,
    stop: &AtomicBool,
    draw: &mut dyn FnMut(&mut egui::Ui, &Anchor),
    alive: &dyn Fn() -> bool,
) {
    let mut runner = Runner::new(super::dressed());
    let (mut frame_in, mut list, mut read) = (Vec::new(), vec![0_u8; MAX_LIST], 0);
    while !stop.load(Ordering::Acquire) && alive() {
        if !shared.wait_frame(LOOK_MS) {
            continue;
        }
        let Some(sequence) = section::read_frame(shared, read, &mut frame_in) else { continue };
        read = sequence;
        // A frame-in that is none, or a list above the cap: the view shows nothing new.
        let Ok(len) = runner.run(&frame_in, &mut list, draw) else { continue };
        let written = list.get(..len).unwrap_or_default();
        if let Ok(head) = paint::head(written)
            && section::write_paint(shared, head.serial, written)
        {
            shared.signal_paint();
        }
    }
}
