//! The monitor the window is on, whose size is the game's picture for "Same as the game" and what the
//! setup of a first start recommends for.

use bsp_model::units::FrameSize;
use egui::Context;

use crate::page::SettingsPage;

/// Takes the size of the monitor the window is on, when egui knows it and it changed.
pub(crate) fn take(page: &mut SettingsPage, ctx: &Context) {
    let viewport = ctx.input(|input| input.viewport().clone());
    let (Some(points), Some(scale)) = (viewport.monitor_size, viewport.native_pixels_per_point)
    else {
        return;
    };
    let screen = FrameSize::new(pixels(points.x * scale), pixels(points.y * scale));
    if screen != page.screen && screen.width > 0 && screen.height > 0 {
        page.screen = screen;
        page.refresh();
    }
}

/// A monitor's side in pixels from egui's points times its scale; a side below 0 is 0.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a monitor's side")]
fn pixels(side: f32) -> u32 {
    side.round().max(0.0) as u32
}
