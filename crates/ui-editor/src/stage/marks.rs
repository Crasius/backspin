//! How often the page draws while its clip plays ([`watch`]): the video shows itself, so only for what
//! moves beside it.
//!
//! - **The playhead** moves with every pixel of the strip, and the clock's text with every second.
//! - **A layer over the video** (an add-on's, `super::overlay`) goes with the picture: it is drawn with
//!   every one.
//! - **A clip read from far away** is looked after ten times a second (`super::remote`): the play has to
//!   stop before its bytes run out.

use bsp_model::time::TimeSpan;
use egui::Context;

use super::layout::Places;
use super::{Editor, overlay};

const SECOND: TimeSpan = TimeSpan::from_secs(1);
const FAR_AWAY: TimeSpan = TimeSpan::from_millis(100);

/// Tells the player when the page wants to draw.
pub(super) fn watch(editor: &mut Editor, places: &Places, ctx: &Context) {
    let most = if editor.remote.is_some() { FAR_AWAY } else { SECOND };
    let pixels = places.strip.width() * ctx.pixels_per_point();
    let step =
        (!overlay::stands_over(editor)).then(|| step(editor.player.duration(), pixels, most));
    editor.player.watch(step);
}

/// The time a playhead takes for one of `pixels` through `length`, at most `most`.
fn step(length: TimeSpan, pixels: f32, most: TimeSpan) -> TimeSpan {
    if pixels < 1.0 {
        return most;
    }
    TimeSpan::from_secs_f64(length.as_secs_f64() / f64::from(pixels)).min(most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_draws_for_each_pixel_of_its_playhead_and_each_second_of_its_clock() {
        let half_a_minute = TimeSpan::from_secs(30);
        assert_eq!(step(half_a_minute, 1_000.0, SECOND), TimeSpan::from_millis(30));
        assert_eq!(step(TimeSpan::from_secs(3_600), 1_000.0, SECOND), SECOND);
        assert_eq!(step(half_a_minute, 0.0, SECOND), SECOND, "full screen without its controls");
    }
}
