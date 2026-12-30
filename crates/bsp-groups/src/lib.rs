//! What several add-ons put into one place, merged by the groups they name
//! ([`backspin_contract::group`]).
//!
//! The app and the recorder give [`merge`] what the add-ons have for a place, in the user's order
//! of them and without what the user hid; what comes back is what stands there, as rows and rows in
//! rows. It decides nothing about looks: a menu draws a [`Row::Group`] as a submenu, the settings as
//! an item with tabs.
//!
//! - **Order**: the user's order of add-ons, then an add-on's own `order`, then the order it adds
//!   them in. A group stands where its first entry does. No `order` reaches past another add-on.
//! - **A spot** ([`Known::is_spot`]) is a part of the menu itself: its entries stand there, and
//!   fold into one line with its word once several add-ons have some. The place asks for each spot
//!   where it stands ([`Merged::take`]).
//! - **Alone**: when a single add-on is in a group at all, whatever it has to say about this clip,
//!   and all its entries have words for standing alone, they stand in place of the group.
//! - **Words** of a group Backspin knows are Backspin's, in the language in use. Else those of the
//!   add-on whose key it is, else of the first that brings some. Where two groups beside each other
//!   read the same, the name of the add-on each is from follows.
//! - **What cannot stand is left out and named** ([`Merged::left_out`]): more than a menu may hold
//!   all in all. An entry of a group that can be none stands as if it had named none.

mod hints;
mod known;
mod merge;
#[cfg(test)]
mod tests;

pub use hints::hints;
pub use known::{icon, word};
pub use merge::{LeftOut, Merged, Own, Row, merge};

bsp_i18n::catalog!("en", "de", "es");
