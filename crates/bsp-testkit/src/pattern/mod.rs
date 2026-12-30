//! The pattern window of the end-to-end check (rule `testing`, End to end): a window the test
//! opens itself, so capture tests never see the user's screen.
//!
//! - **Window** (rule `anticheat`, AC-05; rule `testing`, Running). A borderless popup with
//!   `WS_EX_NOACTIVATE`, shown without activation, never topmost, layered or transparent, at the
//!   top-left of the primary monitor's work area. It never takes the user's focus. Its thread is
//!   per-monitor DPI aware, so Windows never stretches it and a capture sees its exact pixels.
//! - **Picture** ([`paint_pattern`], [`decode_counter`]). The frame counter as black and white
//!   blocks with a check row, and a moving bar; `code.rs` holds the layout. The decoder reads the
//!   number back from a captured or decoded frame without OCR.
//! - **Rate.** The window's own thread paints on the CPU into a reused buffer, uploads it into the
//!   back buffer of a flip-model swap chain and presents without vsync, paced by a
//!   high-resolution waitable timer on absolute deadlines (`start + n * period` on the QPC clock),
//!   so the rate does not drift. Between frames it handles its messages.
//! - **Presents.** Each frame is logged ([`Present`]): when it was due, when its `Present`
//!   returned, and the swap chain's frame statistics right after it, so a test can tell a frame
//!   the window presented late or never had on screen (a source-side miss) from one the capture
//!   lost.
//! - **Phases** ([`Phase`]). [`PatternWindow::show`] switches the window to black frames at the
//!   same rate (a capture of one colour) or to no presents at all (nothing new for DWM to
//!   compose), and back to the counter, for the capture health checks.
//! - **Resize** ([`PatternWindow::resize`]). The render thread gives the window and its swap
//!   chain a new size between two frames, its top-left corner, z-order and focus unchanged, as a
//!   game does when it changes its window mode or resolution; the call returns once both have it,
//!   so the next frame is painted at the new size. [`PatternWindow::resize_for`] returns some
//!   frames later instead: one after the other they drag the window's edge.
//! - **GPU.** [`display_device`] creates a D3D11 device on the adapter that drives the primary
//!   monitor (the machine may also have an iGPU and virtual display adapters, so the default
//!   adapter is not it), with BGRA support and multithread protection, for the window and for the
//!   test's capture; [`primary_monitor`] is that monitor, for a test that captures it.
//!   [`Readback`] copies a captured texture into a staging texture and maps it, for the test only
//!   (PL-06 keeps read-backs out of the pipeline).

mod code;
mod platform;

pub use code::{CODE_BITS, MIN_BLOCK, block_side, decode_counter, paint_pattern};
pub use platform::gpu::{Readback, display_device, primary_monitor, texture_size};
pub use platform::window::{OnScreen, PatternWindow, Phase, Present};
