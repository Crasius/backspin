//! How the user moves and sizes a layer of an add-on on the player's picture ([`layer`]): by the
//! pointer and by the keys ([`part`]), landing on the snap lines ([`snap`]). The rules of places and
//! sizes are pure ([`rules`]).

pub mod layer;
mod part;
pub mod rules;
pub mod snap;

bsp_i18n::catalog!("en", "de", "es");

use egui::Vec2;

use rules::Corner;

/// What a press on a layer holds while the pointer is down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// The layer, held this far from its centre.
    Move(Vec2),
    /// The handle on this corner.
    Size(Corner),
}
