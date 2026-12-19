//! The quick-add popover's list: the collections the user most likely wants to put clips into
//! next, narrowed by what they typed.
//!
//! - **Matching** is without case, on the collection's own name: a name that starts with the
//!   typed text first, then a name that holds it elsewhere. Nothing typed matches every
//!   collection, all in the first group.
//! - **Within a group** the collections used most recently come first ([`Collection::used`],
//!   set when the user adds clips by hand), then the others by name, then by their path, so
//!   two "Aces" under different parents keep a stable order.

use std::cmp::Reverse;

use super::tree::{Collection, Collections};
use crate::time::WallTime;

/// One candidate and what orders it (module doc), compared field by field.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    starts_elsewhere: bool,
    recent_first: Reverse<Option<WallTime>>,
    name: String,
    path: String,
}

/// Up to `limit` collections for the typed text `typed`, in the order of the module doc.
pub fn suggestions<'a>(
    collections: &'a Collections,
    typed: &str,
    limit: usize,
) -> Vec<&'a Collection> {
    let typed = typed.trim().to_lowercase();
    let mut ranked: Vec<(Rank, &Collection)> = collections
        .all()
        .iter()
        .filter_map(|held| {
            let name = held.name().to_lowercase();
            let starts_elsewhere = !name.starts_with(&typed);
            if starts_elsewhere && !name.contains(&typed) {
                return None;
            }
            let path = collections.path_name(held.id()).to_lowercase();
            let recent_first = Reverse(held.used());
            Some((Rank { starts_elsewhere, recent_first, name, path }, held))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    ranked.into_iter().take(limit).map(|(_, held)| held).collect()
}
