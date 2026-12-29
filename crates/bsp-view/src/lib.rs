//! What is true of an add-on's view whatever paints it: how large each part is, where it stands,
//! what a hand does to it, and what shows until the add-on answers.
//!
//! **The core decides what stands where and what happens. A painter knows letters, pixels and
//! hands.** Two painters stand on it: `ui-view` draws the app's views with egui, `bsp-draw` the
//! covers of videos without a window. `tests/tiny.rs` is a third one in a few dozen lines, the proof
//! that [`Stage`] is enough and the place to start for the next one.
//!
//! - **The core calls the painter** ([`Stage`]), in the middle of a frame. There is no list of
//!   things to paint in between: what a hand does over a rect ([`Stage::touch`]) has to be known in
//!   the same frame, and only the painter knows its layers, its popups and who has the keyboard.
//! - **A frame is one [`View`].** [`View::high`] asks the tree how large it is, from the leaves up;
//!   [`View::draw`] hands out rects from the root down. The painter's own parts (a tree's line, a
//!   card of settings) hold nodes too and hand them back to the same `View`, which is why their
//!   methods take it and not `&mut self`.
//! - **A kind is one module** (`kind`) that answers every question about it, and one `match` leads
//!   from [`Kind`] to it. A new kind does not compile until each is answered.
//! - **What has to outlive a frame**, a list's columns or a change on its way ([`state`]), the
//!   painter remembers under an [`Id`]. Nothing is kept here.
//! - **Nothing here is a framework's.** [`Id`], [`Rect`] and [`Color`] are the core's own; repo-lint
//!   refuses a UI crate in this one.
//! - **A picture** has no hands and no controls: [`plain`] makes the tree of one, and its painter
//!   answers [`Stage::touch`] with nothing.
//!
//! [`Kind`]: backspin_contract::view::Kind

#![forbid(unsafe_code)]

mod above;
mod acts;
mod alive;
pub mod board;
mod geometry;
mod hands;
mod id;
mod kind;
pub mod look;
mod outline;
mod paint;
mod plain;
mod stage;
pub mod state;
mod surface;
mod turns;
mod view;

pub use above::Floating;
pub use alive::World;
pub use geometry::{Pos, Rect, Size};
pub use hands::Event;
pub use id::Id;
pub use kind::chip::{Pill, pill};
pub use kind::column::is_settings_card;
pub use kind::item::has_carets;
pub use plain::plain;
pub use stage::{
    Color, Dropping, Is, Letters, Measured, Paint, Piece, Reach, Role, Round, Said, Scrolled,
    Slide, Stage, Touch, Words,
};
pub use surface::{Along, Filled, Form, Frame, Group, Rgba, Surface};
pub use view::{View, child_id, children, gap, gives_way, is_control, takes_click};
