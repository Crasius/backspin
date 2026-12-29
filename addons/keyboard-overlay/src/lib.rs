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
        let drawn = &frame.drawn;
        let caps: Vec<Option<Cap>> =
            drawn.pieces.iter().map(|piece| board::cap_of(&piece.id)).collect();
        let has_mouse_cap = caps.iter().flatten().any(|cap| !matches!(cap, Cap::Key(_)));
        let has_data = |about: &input::About| about.has_keys || (about.has_mouse && has_mouse_cap);
        if !input::about(clip).is_some_and(|about| has_data(&about)) {
            return Drawing::default();
        }
        let from = frame.at - millis(keys::SETTLED_MS.into());
        let Some(input) = input::between(clip, from, frame.at) else { return Drawing::default() };
        let ramp = if drawn.is_still { 0 } else { keys::RAMP_MS };
        let states = keys::state(&input, &caps, ramp, frame.at.0);
        let look = frame.look::<KeysLook>().normalized();
        let units = f32::from(drawn.grid[1].max(1)) / 4.0;
        let size = [frame.width, frame.height];
        caps::draw(&drawn.pieces, &states, &look, (size, frame.height / units))
    }
}

backspin::export!(KeyboardOverlay);

#[cfg(test)]
mod tests;
