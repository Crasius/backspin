//! Add-ons that do not know each other on one page, as the app draws it: the one that opens a place,
//! those that fill it, and what the user sees when one of them comes, goes or says nothing.

#![expect(clippy::unused_self, reason = "views are methods, as in any add-on")]

mod arranged;
mod page;
