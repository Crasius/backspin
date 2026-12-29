//! What add-ons show, drawn by the app.
//!
//! - [`places`]: where something can be added, who did, and what it shows there now.
//! - [`Painter`]: a view's tree drawn with the app's own widgets, and what the user does to it sent
//!   back.
//! - [`drawing`]: free shapes, in a view or over the player's picture.
//! - [`looks`]: the colours add-ons bring, for the app or for their own pages.
//! - [`form`]: an add-on's settings.
//! - [`parts`]: what a view needs of the app: its pictures and its own big parts.
#![forbid(unsafe_code)]

#[cfg(test)]
mod bench;
mod board;
mod columns;
mod controls;
mod drag;
pub mod drawing;
mod field;
pub mod form;
#[cfg(test)]
mod gallery;
mod items;
mod layout;
mod limits;
mod list;
mod look;
pub mod looks;
#[cfg(test)]
mod measure;
mod menus;
pub mod painter;
pub mod parts;
mod picker;
pub mod places;
mod settings;
mod shows;
mod split;
mod state;
#[cfg(test)]
mod tests;
mod words;

pub use drag::Carried;
pub use looks::Looks;
pub use menus::shortcut;
pub use painter::Painter;
pub use parts::{NoParts, NoPictures, Parts, Pictures, Shown};
pub use places::{Added, Asked, For, Kept, Link, Places};

bsp_i18n::catalog!("en", "de", "es");
