//! One crate's messages in every language it brings, and a named message of one.

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use serde_json::Value as Json;

use crate::language::{LANGUAGES, Language, language};
use crate::message::{Message, Value};

type Messages = HashMap<Box<str>, Message>;

/// A crate's messages ([`crate::catalog!`]).
pub struct Catalog {
    /// Per language its tag and its file, the source first.
    files: &'static [(&'static str, &'static str)],
    /// The files read so far, in the order of [`LANGUAGES`].
    read: [OnceLock<Messages>; LANGUAGES.len()],
}

impl Catalog {
    #[doc(hidden)]
    pub const fn new(files: &'static [(&'static str, &'static str)]) -> Self {
        Self { files, read: [const { OnceLock::new() }; LANGUAGES.len()] }
    }

    /// The words of `key` in the language in use; the key itself for one no file has.
    pub fn say(&'static self, key: &'static str) -> &'static str {
        self.find(language(), key).map_or(key, |(message, _)| message.words())
    }

    /// The words of `key` with `values` in their places.
    pub fn say_with(&'static self, key: &str, values: &[(&str, Value<'_>)]) -> String {
        self.say_in(language(), key, values)
    }

    fn say_in(
        &'static self,
        wanted: &'static Language,
        key: &str,
        values: &[(&str, Value<'_>)],
    ) -> String {
        self.find(wanted, key)
            .map_or_else(|| key.to_owned(), |(message, language)| message.write(values, language))
    }

    /// The message of `key` and the language it is written in: `wanted`, else the source.
    fn find(
        &'static self,
        wanted: &'static Language,
        key: &str,
    ) -> Option<(&'static Message, &'static Language)> {
        let [source, ..] = &LANGUAGES;
        let said_in = |language: &'static Language| {
            self.messages(language).and_then(|messages| messages.get(key)).map(|m| (m, language))
        };
        said_in(wanted).or_else(|| said_in(source))
    }

    fn messages(&'static self, language: &'static Language) -> Option<&'static Messages> {
        let read = self.read.get(language.place())?;
        Some(read.get_or_init(|| {
            let file = self.files.iter().find(|(tag, _)| *tag == language.tag);
            file.map(|(_, json)| parse(json)).unwrap_or_default()
        }))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn files(&self) -> &'static [(&'static str, &'static str)] {
        self.files
    }
}

impl fmt::Debug for Catalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.files.iter().map(|(tag, _)| tag)).finish()
    }
}

/// The messages of a file. One that does not read is left out, so its key falls back; the
/// crate's check names it before it ships.
fn parse(file: &str) -> Messages {
    let mut messages = Messages::new();
    if let Ok(json) = serde_json::from_str(file) {
        flatten(&json, "", &mut |key, words| {
            if let Ok(message) = Message::parse(words) {
                messages.insert(key.into(), message);
            }
        });
    }
    messages
}

/// Calls `each` with every message of `json` under its dotted key.
pub(crate) fn flatten(json: &Json, key: &str, each: &mut impl FnMut(&str, &str)) {
    match json {
        Json::Object(entries) => {
            for (name, entry) in entries {
                let path = if key.is_empty() { name.clone() } else { format!("{key}.{name}") };
                flatten(entry, &path, each);
            }
        }
        Json::String(words) => each(key, words),
        _ => {}
    }
}

/// A message by its name, said when asked ([`crate::text!`]).
#[derive(Clone, Copy)]
pub struct Text {
    catalog: &'static Catalog,
    key: &'static str,
}

impl Text {
    #[doc(hidden)]
    pub const fn new(catalog: &'static Catalog, key: &'static str) -> Self {
        Self { catalog, key }
    }

    /// `words` that read the same in every language, for a test's own tables.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn plain(words: &'static str) -> Self {
        static NO_FILES: Catalog = Catalog::new(&[]);
        Self::new(&NO_FILES, words)
    }

    /// Its words in the language in use.
    pub fn get(self) -> &'static str {
        self.catalog.say(self.key)
    }

    /// Whether `words` are its words in any language: for words another process sent, which may
    /// have switched a moment earlier or later.
    pub fn is(self, words: &str) -> bool {
        let said = |language| self.catalog.messages(language)?.get(self.key).map(Message::words);
        LANGUAGES.iter().any(|language| said(language) == Some(words))
    }

    /// Its words in English whatever the language in use: for what a file keeps.
    pub fn source(self) -> &'static str {
        let [source, ..] = &LANGUAGES;
        let messages = self.catalog.messages(source);
        messages.and_then(|messages| messages.get(self.key)).map_or(self.key, Message::words)
    }

    pub(crate) fn said_in(
        self,
        language: &'static Language,
        values: &[(&str, Value<'_>)],
    ) -> String {
        self.catalog.say_in(language, self.key, values)
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.catalog, other.catalog) && self.key == other.key
    }
}

impl Eq for Text {}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Text({})", self.key)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.get())
    }
}
