//! Add-ons that do not know each other on one page, as the app draws it: the one that opens a place,
//! those that fill it, and what the user sees when one of them comes, goes or says nothing.

#![expect(clippy::unwrap_used, reason = "a test fails so")]
#![expect(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    reason = "views are methods that take what they are handed, as in any add-on"
)]

mod arranged;
mod awake;
mod host;
mod page;
mod points;
mod rows;
