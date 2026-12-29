//! What a language file holds, for everybody who reads one: Backspin itself (`bsp-i18n`), an
//! add-on (`backspin::words`), the macro that compares a `t!` with the English file while it
//! compiles, and the check of a whole crate.
//!
//! - [`message`]: one message in the ICU message format, read and written.
//! - [`rules`]: which amounts a language calls one, few or many.
//! - [`check`]: the files against each other and against the code.
//!
//! It is compiled into every add-on, so it is small: no data of Unicode, nothing kept.

pub mod check;
pub mod message;
pub mod rules;

use std::collections::BTreeMap;

pub use message::{By, Given, Message, SyntaxError, Tongue, grouped, plain};

/// The messages of a file by their dotted keys: `{"delete": {"title": ".."}}` has `delete.title`.
pub fn read(file: &str) -> Result<BTreeMap<String, String>, serde_json::Error> {
    let mut messages = BTreeMap::new();
    flatten(&serde_json::from_str(file)?, "", &mut |key, words| {
        messages.insert(key.to_owned(), words.to_owned());
    });
    Ok(messages)
}

/// Calls `each` with every message of `json` under its dotted key.
pub fn flatten(json: &serde_json::Value, key: &str, each: &mut impl FnMut(&str, &str)) {
    match json {
        serde_json::Value::Object(entries) => {
            for (name, entry) in entries {
                let path = if key.is_empty() { name.clone() } else { format!("{key}.{name}") };
                flatten(entry, &path, each);
            }
        }
        serde_json::Value::String(words) => each(key, words),
        _ => {}
    }
}
