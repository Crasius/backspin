//! The keyboard over a clip: which keys are down, and how far.
//!
//! - [`board`]: the caps, where they sit and in which sets.
//! - [`look`]: what the user chooses, and its presets; [`inspector`]: what the app's editor shows of
//!   it.
//! - [`keys`]: how each cap is pressed at a time.
//! - [`caps`]: the shapes of it.

pub mod board;
pub mod caps;
pub mod inspector;
pub mod keys;
pub mod look;

use backspin::prelude::*;

use board::Cap;
use look::KeysLook;

#[derive(Default)]
pub struct KeyboardOverlay;

impl Addon for KeyboardOverlay {
    fn setup(app: &mut Setup<Self>) {
        app.enabled_by_default();
        app.overlay("keys", t!("part.keys"), Self::paint)
            .icon(Icon::KEYBOARD)
            .layer(inspector::layer())
            .needs_input();
        app.may(Permission::Input, t!("may.input"));
    }
}

impl KeyboardOverlay {
    #[expect(clippy::unused_self, reason = "a painter is a method, as in any add-on")]
    fn paint(&self, clip: &Clip, frame: &Frame) -> Drawing {
        let layer = &frame.drawn;
        let caps: Vec<Option<Cap>> =
            layer.pieces.iter().map(|piece| board::cap_of(&piece.id)).collect();
        if !has_input_for(&caps, clip) {
            return Drawing::default();
        }

        // Far enough back that every press before it has faded.
        let start = frame.at - millis(keys::SETTLED_MS.into());
        let Some(input) = input::between(clip, start, frame.at) else {
            return Drawing::default();
        };
        let ramp_ms = if layer.is_still { 0 } else { keys::RAMP_MS };
        let cap_states = keys::state(&input, &caps, ramp_ms, frame.at.0);

        let look = frame.look::<KeysLook>().normalized();
        let rows = f32::from(layer.grid[1].max(1)) / board::CELLS_PER_KEY;
        let key_height = frame.height / rows;
        let size = [frame.width, frame.height];
        caps::draw(&layer.pieces, &cap_states, &look, (size, key_height))
    }
}

/// Whether the clip knows what one of these caps did: its keys, or its mouse where a cap is a
/// button or the wheel.
fn has_input_for(caps: &[Option<Cap>], clip: &Clip) -> bool {
    let shows_mouse = caps.iter().flatten().any(|cap| !matches!(cap, Cap::Key(_)));
    input::about(clip).is_some_and(|about| about.has_keys || (about.has_mouse && shows_mouse))
}

backspin::export!(KeyboardOverlay);

#[cfg(test)]
mod tests;
