//! What the user's hands do to a view, from the pointer and the keys to what the add-on hears.
//!
//! - [`gestures`] tells apart what a hand does. It knows no node and no pixel.
//! - [`under`] knows who stands under it, and in which states that puts them.
//! - [`acts`] does what is meant in the app, and tells the add-on.
//! - [`keyboard`]: whom it reaches, where Tab stops, what the keys do.
//! - [`turning`]: numbers and places that are turned, with [`turns`] for what a hand makes of one.
//! - [`above`]: what opens over a node.
//! - [`drops`]: what is carried over the app, who gets it and where on them.

pub(crate) mod above;
pub(crate) mod acts;
pub(crate) mod drops;
pub(crate) mod gestures;
mod keyboard;
mod turning;
pub(crate) mod turns;
pub(crate) mod under;

pub use gestures::Event;
pub(crate) use gestures::{Act, Did, Done, Hands, Heard, Taker, Whom};
