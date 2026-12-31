//! The app's window ([`run`]): its loop, its device, its painter, and the app as they see it. An
//! [`App`] knows its frames ([`Frame`]) and nothing of what opens the window or paints it, so the
//! walkthroughs open the same app without a window (`test_support`).
//!
//! The painter (`painter`) draws what egui made of a frame with Direct3D 11. The pictures of the
//! tests are drawn by the same one.

mod canvas;
mod error;
pub mod film;
mod films;
mod leaving;
mod ledger;
pub mod live;
pub mod over;
mod painter;
mod platform;
mod shaders;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod window;

use std::time::Duration;

use raw_window_handle::{HandleError, HasWindowHandle, WindowHandle};

pub use error::DrawError;
pub use window::{Ahead, CardInfo, MakeApp, Problem, Setup, run};
pub use winit::window::Window;

/// What a window shows.
pub trait App {
    /// Changes the input of a pass before egui reads it.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, _raw: &mut egui::RawInput) {}

    /// What every pass does, also one that draws nothing because the window is minimized.
    fn logic(&mut self, ctx: &egui::Context);

    /// Whether all pictures of the page drawn last are there, but for the films, which the window knows
    /// itself. A window that gave its device back shows the picture it kept until then.
    fn is_whole(&self) -> bool {
        true
    }

    /// Lets go of every picture the app holds (`TextureHandle`), because the device they were on is
    /// gone. What a page draws next it makes anew.
    fn forget_pictures(&mut self, ctx: &egui::Context);

    /// Draws the page into the root `ui`, after [`Self::logic`] in the same pass.
    fn ui(&mut self, ui: &mut egui::Ui, frame: &Frame<'_>);
}

/// What the app gets to know of its window with each drawn pass. It stands for the window's handle:
/// a test's frame has none and says so ([`HandleError::Unavailable`]).
#[derive(Clone, Copy, Default)]
pub struct Frame<'a> {
    window: Option<&'a dyn HasWindowHandle>,
    cpu: Option<Duration>,
    card: Option<&'a CardInfo>,
}

impl<'a> Frame<'a> {
    /// A frame of `window`; `cpu` is the processor time of the one before it, none for the first.
    pub fn new(window: &'a dyn HasWindowHandle, cpu: Option<Duration>) -> Self {
        Self { window: Some(window), cpu, card: None }
    }

    /// The same frame, drawn by `card`.
    #[must_use]
    pub fn on(self, card: Option<&'a CardInfo>) -> Self {
        Self { card, ..self }
    }

    /// What draws the window's pictures.
    pub fn card(&self) -> Option<&CardInfo> {
        self.card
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
