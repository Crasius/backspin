//! Layout helpers: the page head, cards and settings rows ([`panel`]), the one dialog ([`dialog`]),
//! the column of controls a card lines up ([`mod@column`]), a settings page's frame shared by the
//! app's and the add-ons' pages ([`page`]), rows and their plates ([`row`]), padded scrolling pages
//! with a stable gutter ([`scroll`]) and heights that settle instead of jumping ([`settle`]).

pub mod column;
pub mod dialog;
pub mod page;
pub mod panel;
pub mod row;
pub mod scroll;
pub mod settle;
