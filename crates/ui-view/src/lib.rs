//! What add-ons show, drawn by the app.
//!
//! - [`places`]: where something can be added, who did, and what it shows there now.
//! - [`Painter`]: a view's tree drawn with the app's own widgets, and what the user does to it sent
//!   back. What stands where and what a click does is `bsp-view`'s; this crate is its painter.
//! - [`areas`]: what stands beside, around and instead of a part of the app or of an add-on.
//! - [`sheet`]: a dialog of an add-on's own, and a stage like the clip viewer.
//! - [`popup`]: a small dialog, under what the user picked in the add-on.
//! - [`drawing`]: free shapes, in a view or over the player's picture.
//! - [`looks`]: the colours add-ons bring, for the app or for their own pages.
//! - [`form`]: an add-on's settings.
//! - [`menu`]: what add-ons have in a menu, as it stood when that opened.
//! - [`parts`]: what a view needs of the app: its pictures, its clips and its wall. [`players`]: and the
//!   clips that play in it.
#![forbid(unsafe_code)]

pub mod areas;
mod controls;
pub mod drawing;
pub mod form;
mod limits;
mod look;
pub mod looks;
pub mod menu;
mod nodes;
pub mod painter;
pub mod parts;
pub mod places;
pub mod players;
pub mod popup;
pub mod sheet;
mod stage;
#[cfg(test)]
mod tests;

pub use bsp_view::Carried;
pub use controls::drag::carry;
pub use controls::menus::{KeyTurn, shortcut};
pub use looks::Looks;
pub use nodes::clips::order::{At, Order};
pub use painter::Painter;
pub use parts::{Everything, NoParts, NoPictures, Own, Parts, Pictures, Shown};
pub use places::{
    Added, Around, Asked, For, Kept, Link, MoveSaid, Pick, Picked, Places, Run, Wants,
};
pub use players::{Film, Level, Players, Playhead, Strip, Whose};

bsp_i18n::catalog!("en", "de", "es");
