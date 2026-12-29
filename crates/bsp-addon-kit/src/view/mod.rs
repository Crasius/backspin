//! An add-on's views: ordinary egui code on the app's theme and widgets, run in the add-on's
//! program without a window. A frame-in comes through the shared section the app created, a paint
//! list goes back through it; the app checks and draws the list and never waits for it.
//!
//! - [`Runner`] (`runner`): one egui pass per frame-in, the tessellated meshes out as a paint
//!   list. It knows no section, so a test runs it in memory.
//! - [`OpenView`] (`thread`): the runner on a thread of its own against a section.
//! - [`Pages`]: the open settings pages of a program that keeps copies (`crate::copies::Shows`).
//! - [`dressed`]: a context with the app's fonts, styles and focus rings, so a view looks like
//!   the app's own page; the theme and reduced motion then follow every frame-in.
//! - [`progress`](mod@progress): the bar of work that goes on, on a settings card.
//! - [`rules`]: the rules' cards every storage add-on's settings page draws.
//! - [`uploads`]: the card with what the uploads do and how far they are, the same on every one of
//!   those pages.
//! - [`network`]: the Network and Upload hours cards of an add-on that uploads over the user's
//!   line, with the speed test's row ([`speed`]).

pub mod network;
pub mod progress;
pub mod rules;
pub mod speed;
pub mod uploads;

mod pages;
mod runner;
mod thread;

pub use pages::Pages;
pub use runner::Runner;
pub use thread::{Draw, OpenView};

use bsp_model::settings::Theme;

/// A context dressed as the app's (module doc): the app's fonts and both styles, the focus
/// rings of `ui-widgets`. The dark theme until the first frame-in says otherwise.
pub fn dressed() -> egui::Context {
    let ctx = egui::Context::default();
    ui_theme::theme::install(&ctx, Theme::Dark, false);
    ui_widgets::install(&ctx);
    ctx
}
