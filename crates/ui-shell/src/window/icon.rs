//! The window's icons in both of their sizes ([`dress`]), out of the program's own resources.
//!
//! Windows takes the small one for the caption and Alt+Tab's list and the big one for the taskbar. A
//! window that names only one has the other scaled from it. Both follow the scale of the display the
//! window stands on.

use winit::dpi::PhysicalSize;
use winit::platform::windows::{IconExtWindows as _, WindowExtWindows as _};
use winit::window::{Icon, Window};

/// The number the programs' build gives their icon (`winresource`'s first).
const ICON: u16 = 1;
/// The sides on a display at 100 %.
const SMALL: f64 = 16.0;
const BIG: f64 = 32.0;

pub(crate) fn dress(window: &Window) {
    let icon = |side: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an icon has a few dozen pixels a side"
        )]
        let side = (side * window.scale_factor()).round() as u32;
        // A test's program has none.
        Icon::from_resource(ICON, Some(PhysicalSize::new(side, side))).ok()
    };
    window.set_window_icon(icon(SMALL));
    window.set_taskbar_icon(icon(BIG));
}
