//! What add-ons show, drawn by the app.
//!
//! - [`places`]: where something can be added, who did, and what it shows there now.
//! - [`Painter`]: a view's tree drawn with the app's own widgets, and what the user does to it sent
//!   back.
//! - [`parts`]: what a view needs of the app: its pictures and its own big parts.
#![forbid(unsafe_code)]

#[cfg(test)]
mod bench;
mod controls;
mod layout;
mod look;
pub mod painter;
pub mod parts;
pub mod places;
#[cfg(test)]
mod tests;
mod words;

pub use painter::Painter;
pub use parts::{NoParts, NoPictures, Parts, Pictures, Shown};
pub use places::{Added, Asked, Kept, Link, Places};
