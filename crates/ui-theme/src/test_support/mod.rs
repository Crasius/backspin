//! Checks for the kittest walkthroughs of every UI crate (feature `test-support`); none needs a
//! graphics card:
//!
//! - [`install`]: the theme and fonts as the app sets them, the per-frame accessibility check
//!   ([`a11y_check`], UT-03), the shape capture the layout checks read and the pictures a shot is
//!   drawn with. Pass it to `Harness::builder().with_context_setup(..)`.
//! - [`clip_check`]: one painted frame's layout problems (cut text, overlapping text, widening
//!   widgets, controls off the window or on each other, popups the window cuts) and elided text
//!   without a tooltip.
//! - [`clip_audit`]: walks a screen through the window sizes and pixel densities of UT-02.
//! - [`asked_from`]: whether the last pass's repaint requests came from a source file (UT-04).
//! - [`shapes_now`]: what a pass painted, the parts that move without a pass included.
//! - [`shots`]: a PNG of the harness when `BSP_SHOTS` names a folder.
//! - [`wait`]: the wait between two frames on the context's repaint requests, and the
//!   seen-time hang guard every UI crate's waits share.
//!
//! The harness starts under reduced motion (`egui_kittest` sets `animation_time` to 0 after the
//! context setup); a test of motion calls `theme::motion::set_reduced(&ctx, false)` itself.

pub mod a11y_check;
pub mod clip_audit;
pub mod clip_check;
pub mod painted;
pub mod shots;
pub mod wait;

use bsp_model::settings::Theme;
use egui::Context;
pub use ui_shell::test_support::shapes_now;

/// The dark theme with the app's fonts, the accessibility check, the shape capture and the pictures of
/// a shot.
pub fn install(ctx: &Context) {
    install_with(ctx, Theme::Dark);
}

/// [`install`] with the palette `theme` (the harness's `with_theme` must agree for `Light`).
pub fn install_with(ctx: &Context, theme: Theme) {
    crate::theme::install(ctx, theme, true);
    a11y_check::install(ctx);
    painted::install(ctx);
    ui_shell::test_support::keep_pictures(ctx);
}

/// Whether a repaint request of the last pass came from `file` (a path's tail, `/` separated).
pub fn asked_from(ctx: &Context, file: &str) -> bool {
    ctx.repaint_causes().iter().any(|cause| cause.file.replace('\\', "/").ends_with(file))
}

/// The last pass's repaint requests as `file:line` (empty when the frame was idle).
pub fn repaint_sources(ctx: &Context) -> Vec<String> {
    ctx.repaint_causes().iter().map(|cause| format!("{}:{}", cause.file, cause.line)).collect()
}
