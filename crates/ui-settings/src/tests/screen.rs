//! The size of the monitor the page recommends for (`SettingsPage::screen`).

use bsp_model::settings::Settings;
use egui::{ViewportId, vec2};

use super::Settle as _;
use super::{Scratch, harness};

/// egui says the monitor's size in points, which the display scale and the app's own zoom divide.
#[test]
fn the_screen_is_the_monitors_own_pixels_at_any_scale_and_zoom() {
    let scratch = Scratch::new("screen-zoom");
    let mut harness = harness(&scratch, Settings::default(), vec2(1212.0, 800.0));
    for (scale, zoom) in [(1.0, 1.0), (1.25, 1.1), (1.5, 0.9)] {
        harness.ctx.set_zoom_factor(zoom);
        let window = harness.input_mut().viewports.entry(ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(scale);
        window.monitor_size = Some(vec2(2560.0, 1440.0) / (scale * zoom));
        harness.run_settled();
        let screen = harness.state().page().screen();
        assert_eq!((screen.width, screen.height), (2560, 1440), "{scale} x {zoom}");
    }
}
