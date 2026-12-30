//! How much an add-on may show at once, so that no view stops the app or takes it down.
//!
//! What crosses the pipe is looked at once, when it comes ([`content`], the contract's own rule): a
//! view that is over a limit, or whose numbers are none, is never laid out. In its place stands one
//! plain line with the add-on's name ([`refused`]). Views inside views are looked at where they
//! meet, by the painter: at most [`REGIONS`] in each other, none in itself, all of them together
//! [`LEVELS`] deep.

use backspin_contract::place::Content;
use backspin_contract::view::{Kind, TextStyle};
use bsp_i18n::t;

pub(crate) use backspin_contract::limits::{LEVELS, NODES, OUTLINE, Refused, Size, content, size};

/// How many regions may lie in each other.
pub(crate) const REGIONS: usize = 4;
/// The nodes of all views in regions of one page, in one pass over it.
pub(crate) const NESTED: usize = 5 * NODES;

/// What stands in the place of a view that is not shown.
pub(crate) fn refused(why: &Refused, addon_name: &str) -> Content {
    let text = words(why, addon_name);
    Content::View(Kind::text(text, TextStyle::Small).into())
}

pub(crate) fn words(why: &Refused, addon_name: &str) -> String {
    match why {
        Refused::Large => t!("refused.large", name = addon_name),
        Refused::Broken(_) => t!("refused.broken", name = addon_name),
    }
}
