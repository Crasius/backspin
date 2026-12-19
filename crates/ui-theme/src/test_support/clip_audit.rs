//! The clip audit (UT-02): a screen with long data, checked at three window widths at 1x and 2x and
//! at the minimum window above 100 % zoom, with [`super::clip_check`]'s checks at each. The screens
//! and their long data are the calling crate's.

use std::time::Duration;

use egui::{Vec2, vec2};
use egui_kittest::Harness;

use super::clip_check;
use super::wait::Watchdog;

/// One window to check: its size in points and its pixel density.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub size: Vec2,
    pub pixels_per_point: f32,
}

/// Three widths at 1x and 2x, and the minimum window at 125 % and 200 %.
pub const WINDOWS: [Window; 8] = [
    window(960.0, 640.0, 1.0),
    window(960.0, 640.0, 2.0),
    window(1280.0, 800.0, 1.0),
    window(1280.0, 800.0, 2.0),
    window(1920.0, 1080.0, 1.0),
    window(1920.0, 1080.0, 2.0),
    window(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1], 1.25),
    window(MINIMUM_WINDOW[0], MINIMUM_WINDOW[1], 2.0),
];

/// The smallest window the app allows, in points; our own number until `bsp-app` sets it.
pub const MINIMUM_WINDOW: [f32; 2] = [720.0, 480.0];

const fn window(width: f32, height: f32, pixels_per_point: f32) -> Window {
    Window { size: vec2(width, height), pixels_per_point }
}

/// Resizes the harness to `window` and lets the layout settle.
pub fn resize<S>(harness: &mut Harness<'_, S>, window: Window) {
    if (harness.ctx.pixels_per_point() - window.pixels_per_point).abs() > f32::EPSILON {
        harness.set_pixels_per_point(window.pixels_per_point);
        harness.step();
    }
    harness.set_size(window.size);
    // A resize can move a popup or start a picture read. Follow the immediate
    // repaint requests, regardless of how many layout passes they take.
    let mut watchdog = Watchdog::new(Duration::from_secs(10));
    loop {
        harness.step();
        if !harness.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay.is_zero() {
            return;
        }
        assert!(!watchdog.expired(), "layout kept repainting: {:?}", harness.ctx.repaint_causes());
    }
}

/// Every finding of [`clip_check::inspect`] and [`clip_check::untold_elisions`] at each of
/// `windows`, each line prefixed with its window. `screen` names the screen in the lines.
pub fn audit<S>(harness: &mut Harness<'_, S>, screen: &str, windows: &[Window]) -> Vec<String> {
    let mut findings = Vec::new();
    for window in windows {
        resize(harness, *window);
        let at = format!(
            "{screen} at {:.0}x{:.0} @{}x",
            window.size.x, window.size.y, window.pixels_per_point
        );
        let found = clip_check::inspect_with_elisions(harness);
        findings.extend(found.into_iter().map(|finding| format!("{at}: {finding}")));
    }
    findings
}
