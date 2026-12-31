//! What is true of an add-on's view whatever paints it: how large each part is, where it stands,
//! what a hand does to it, and what shows until the add-on answers.
//!
//! **The core decides what stands where and what happens. A painter knows letters, pixels and
//! hands.** Two painters stand on it: `ui-view` draws the app's views with egui, `bsp-draw` the
//! covers of videos without a window. `tests/painter` is a third one, as small as one can be: the
//! place to start for the next. `bsp-view-walks` holds what every painter with hands has to answer
//! to, and a new one runs it with one line (`walks!`).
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
//! - **Where to look.** `view` asks how large a node is and hands out rects, `alive` keeps what
//!   outlives a frame (states, eases, live values), `paint` makes a look of it, `hands` hears the
//!   pointer and the keys, and [`Stage`] is all a painter has to answer.
//! - **Nothing here is a framework's.** [`Id`], [`Rect`] and [`Color`] are the core's own; repo-lint
//!   refuses a UI crate in this one.
//! - **A tool** that shows views to their authors hands a [`Probe`] to one ([`View::watched`]): states
//!   put on it from outside, and a list of what was drawn. No painter has a part in it.
//! - **A picture** has no hands and no controls: `plain` makes the tree of one, and its painter
//!   answers [`Stage::touch`] with nothing.
//!
//! [`Kind`]: backspin_contract::view::Kind

#![forbid(unsafe_code)]

mod alive;
pub mod board;
mod geometry;
mod hands;
mod id;
mod kind;
pub mod look;
mod paint;
mod plain;
mod probe;
mod stage;
pub mod state;
mod view;

pub use alive::World;
pub use geometry::{Pos, Rect, Size};
pub use hands::Event;
pub use hands::above::Floating;
pub use hands::drops::{Carried, Landing, Mark, scrolls_at};
pub use id::Id;
pub use kind::chip::{Pill, pill};
pub use kind::column::is_settings_card;
pub use kind::item::has_carets;
pub use kind::list::number as row_number;
pub use kind::text::time;
pub use paint::surface::{Along, Filled, Form, Frame, Group, Rgba, Surface};
pub use plain::plain;
pub use probe::{Drawn, Forced, Line, Probe, applies};
pub use stage::{
    Arrows, Color, Is, Letters, Measured, Paint, Piece, Reach, Role, Round, Said, Scrolled, Slide,
    Stage, Touch, Words,
};
pub use view::{
    Lane, View, child_id, children, gap, id_of, is_control, root_id, sheet_parts, takes_click,
    tool_id,
};
