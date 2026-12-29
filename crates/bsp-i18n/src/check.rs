//! The check every crate with a catalog runs over its own files and sources, through the test
//! [`crate::catalog!`] adds. What it looks at is [`backspin_words::check`], which an add-on's files
//! go through too (`backspin test`).

use std::path::Path;

use backspin_words::check::{Call, sources};

use crate::catalog::Catalog;
use crate::language::Language;
use crate::message::forms;

/// Panics with every fault of `catalog`, the one of the crate whose test runs (module doc).
///
/// # Panics
/// When a fault is there, or the crate's sources cannot be read.
pub fn assert_complete(catalog: &Catalog) {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo names the crate under test");
    let (calls, _) = sources(&Path::new(&root).join("src")).expect("the crate's sources read");
    let faults = faults(catalog.files(), &calls);
    assert!(faults.is_empty(), "locales:\n{}", faults.join("\n"));
}

pub(crate) fn faults(files: &[(&str, &str)], calls: &[Call]) -> Vec<String> {
    let own = |tag: &str, by| {
        let language = Language::of_tag(tag).filter(|language| language.tag == tag)?;
        Some(forms(language, by))
    };
    backspin_words::check::faults(files, calls, &own, &|_| false)
}
