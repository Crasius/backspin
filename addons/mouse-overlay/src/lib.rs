//! The mouse pad over a clip: how the mouse moved in the moments before the picture.
//!
//! - [`look`]: what the user chooses, its presets, and what the app's editor shows of it.
//! - [`trail`]: the cursor's path at a time.
//! - [`pad`]: the shapes of it.

pub mod look;
pub mod pad;
pub mod trail;

use backspin::prelude::*;

use look::Look;
use pad::PadSize;
use trail::Trail;

/// A click's ring under reduced motion: where it stands in its time, one still ring in place of a
/// growing one.
const STILL_RING: f32 = 0.5;

#[derive(Default)]
pub struct MouseOverlay;

impl Addon for MouseOverlay {
    fn setup(app: &mut Setup<Self>) {
        app.enabled_by_default();
        app.overlay("pad", t!("part.mouse"), Self::paint)
            .icon(Icon::MOUSE)
            .layer(look::layer())
            .needs_input()
            // Under the keys, and before them in the editor.
            .order(-1);
        app.may(Permission::Input, t!("may.input"));
    }
}

impl MouseOverlay {
    #[expect(clippy::unused_self, reason = "a painter is a method, as in any add-on")]
    fn paint(&self, clip: &Clip, frame: &Frame) -> Drawing {
        let Some(about) = input::about(clip).filter(|about| about.has_mouse) else {
            return Drawing::default();
        };
        let look = frame.look::<Look>().normalized();
        let start = Span(frame.at.0 - trail::HISTORY_MS);
        let Some(input) = input::between(clip, start, frame.at) else {
            return Drawing::default();
        };
        let mut trail = Trail::default();
        let counts_per_pad = look::counts_per_pad(&look, about.reach);
        trail::build(&mut trail, &input, &look, counts_per_pad, frame.at.0);
        if frame.drawn.is_still {
            for ring in &mut trail.rings {
                ring.age = STILL_RING;
            }
        }
        pad::draw(&trail, &look, PadSize { px: frame.width, scale: frame.drawn.scale })
    }
}

backspin::export!(MouseOverlay);

#[cfg(test)]
mod tests;
