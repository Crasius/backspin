//! The app's window as the app sees it. An [`App`] knows its frames ([`Frame`]) and nothing of what
//! opens the window or paints it, so the window's code can change without it, and the walkthroughs
//! open the same app without a window (`test_support`).
//!
//! The painter ([`painter`]) draws what egui made of a frame with Direct3D 11. The pictures of the
//! tests are drawn by the same one.

mod error;
pub mod painter;
mod platform;
mod shaders;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

use std::time::Duration;

use raw_window_handle::{HandleError, HasWindowHandle, WindowHandle};

pub use error::DrawError;
pub use platform::Card;

/// What a window shows.
pub trait App {
    /// Changes the input of a pass before egui reads it.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, _raw: &mut egui::RawInput) {}

    /// What every pass does, also one that draws nothing because the window is minimized.
    fn logic(&mut self, ctx: &egui::Context);

    /// Draws the page into the root `ui`, after [`Self::logic`] in the same pass.
    fn ui(&mut self, ui: &mut egui::Ui, frame: &Frame<'_>);
}

/// What the app gets to know of its window with each drawn pass. It stands for the window's handle:
/// a test's frame has none and says so ([`HandleError::Unavailable`]).
#[derive(Clone, Copy, Default)]
pub struct Frame<'a> {
    window: Option<&'a dyn HasWindowHandle>,
    cpu: Option<Duration>,
}

impl<'a> Frame<'a> {
    /// A frame of `window`; `cpu` is the processor time of the one before it, none for the first.
    pub fn new(window: &'a dyn HasWindowHandle, cpu: Option<Duration>) -> Self {
        Self { window: Some(window), cpu }
    }

    /// The processor time the last frame took, without the wait for the display.
    pub fn cpu(&self) -> Option<Duration> {
        self.cpu
    }
}

impl HasWindowHandle for Frame<'_> {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.window.ok_or(HandleError::Unavailable)?.window_handle()
    }
}
