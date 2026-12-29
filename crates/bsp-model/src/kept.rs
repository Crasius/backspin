//! Definitions that a game brings as data, read into the same `'static` parts a crate declares
//! them as.
//!
//! An event names its kind by a reference ([`crate::event::EventKind`]), so that it crosses the
//! pipeline's threads without an allocation. What a package says is therefore read once per
//! process and never freed; whoever reads packages bounds how much that can be (`bsp-games`).
//! Here are the readers of the parts serde does not make by itself.

use serde::{Deserialize, Deserializer};

/// Words that hold for the rest of the process. The name keeps serde's derive from borrowing
/// them from the text it reads.
pub type Str = &'static str;

fn keep(text: String) -> Str {
    Box::leak(text.into_boxed_str())
}

pub fn text<'de, D: Deserializer<'de>>(from: D) -> Result<Str, D::Error> {
    String::deserialize(from).map(keep)
}

pub fn maybe_text<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Str>, D::Error> {
    Option::<String>::deserialize(from).map(|text| text.map(keep))
}

pub fn texts<'de, D: Deserializer<'de>>(from: D) -> Result<&'static [Str], D::Error> {
    let texts = Vec::<String>::deserialize(from)?;
    Ok(Vec::leak(texts.into_iter().map(keep).collect()))
}

pub fn list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> Result<&'static [T], D::Error> {
    Vec::<T>::deserialize(from).map(|list| &*Vec::leak(list))
}

/// A list of definitions, each at a place of its own.
pub fn each<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    from: D,
) -> Result<&'static [&'static T], D::Error> {
    let list = Vec::<T>::deserialize(from)?;
    Ok(Vec::leak(list.into_iter().map(|def| &*Box::leak(Box::new(def))).collect()))
}
