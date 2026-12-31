//! What the user reads, in their language.
//!
//! An add-on keeps its words in files beside its `Cargo.toml`, one per language and all with the
//! same keys, and the code says a key:
//!
//! ```text
//! locales/en.json    { "send": "Send to Discord", "sent": "{count, plural, one {# clip} other {# clips}} sent to {place}" }
//! locales/de.json    { "send": "An Discord senden", "sent": "{count, plural, one {# Clip} other {# Clips}} an {place} gesendet" }
//! ```
//!
//! ```ignore
//! button(t!("send"))                         // &'static str
//! app::tell(t!("sent", count, place = name)) // String
//! const TITLE: Text = text!("send");         // for a table; TITLE.get() says it
//! ```
//!
//! - **`t!` is read while it compiles.** A key that is not in `en.json`, a value the message does
//!   not take or one it misses is an error at that place. What another language lacks is said in
//!   English, and `backspin test` names it.
//! - **A message** is written in the ICU format most translation tools know: `{place}` for a
//!   value, `{count, plural, one {# clip} other {# clips}}` for an amount, `select` for a choice
//!   ([`message`](backspin_words::message) has it all).
//! - **A message the app fills** is said with its places in it, `message!("size")`: a layer's words
//!   ([`crate::layer`]) name a key or a number only the app knows.
//! - **The language changes at once**: a view that said something is drawn again. So say words
//!   where they are drawn, and keep an id, a number or a [`Text`], never finished words. What is
//!   kept with a clip or sent to others has no language; [`in_english`] is for a log or a file.
//! - **Settings** have their words there too, under the field's name; see [`mod@crate::settings`].
//! - **The name and the description** of the add-on are `addon.name` and `addon.description`.
//! - Numbers: [`integer`] and [`decimal`], or `{size, number}` in a message. Days and times:
//!   [`crate::time`].
//!
//! # How it works
//!
//! English stands in the module, each message where it is said, so an add-on that never says one
//! does not carry it. The other languages are files of the package, and the host hands over the
//! one the user reads. **Bound**: a language is kept once it was read, one table for each the user
//! switched to since the add-on started. In a test they are read from the crates' folders
//! (`TestApp::speaks`).

use std::borrow::Cow;
use std::cell::Cell;
use std::fmt;

use backspin_contract::op::Words;
use backspin_words::{By, Given, Message, Tongue, rules};

use crate::run;

pub use backspin_macros::{message, t, text};

/// Where a message stands; written by [`t!`] and [`text!`].
#[doc(hidden)]
#[derive(Debug)]
pub struct Source {
    /// The crate that says it.
    pub of: &'static str,
    /// Its folder, where a test finds the other languages.
    #[cfg(not(target_arch = "wasm32"))]
    pub folder: &'static str,
    pub key: &'static str,
    /// The words themselves for one without values, else the message as `en.json` has it.
    pub english: &'static str,
}

/// A language as it is kept.
pub(crate) struct Learned {
    pub(crate) words: Words,
    signs: Signs,
}

/// How a language writes numbers and calls amounts.
struct Signs {
    tag: &'static str,
    decimal: char,
    group: char,
}

const ENGLISH: Signs = signs("en");

const fn signs(tag: &'static str) -> Signs {
    let (decimal, group) = rules::signs(tag);
    Signs { tag, decimal, group }
}

impl Tongue for Signs {
    fn decimal(&self) -> char {
        self.decimal
    }

    fn group(&self) -> char {
        self.group
    }

    fn form(&self, by: By, digits: &str) -> &'static str {
        rules::form(self.tag, by, digits)
    }
}

impl Learned {
    pub(crate) fn new(mut words: Words) -> Self {
        for own in words.messages.values_mut() {
            own.values_mut().for_each(without_quotes);
        }
        let tag = rules::KNOWN.iter().find(|tag| **tag == words.language);
        Self { words, signs: tag.map_or(ENGLISH, |tag| signs(tag)) }
    }

    fn message(&'static self, source: &Source) -> Option<&'static str> {
        let own = self.words.messages.get(source.of);
        let found = own.and_then(|own| own.get(source.key)).map(String::as_str);
        #[cfg(not(target_arch = "wasm32"))]
        let found = found.or_else(|| files::message(source, &self.words.language));
        found
    }
}

/// A message without values is said as it stands, so its quoted signs lose their quotes here.
fn without_quotes(message: &mut String) {
    if message.contains('\'')
        && let Some(words) = Message::parse(message).ok().and_then(|read| read.words())
    {
        *message = words.into_owned();
    }
}

thread_local! {
    static IN_ENGLISH: Cell<bool> = const { Cell::new(false) };
}

/// The language in use; `None` for English.
fn in_use() -> Option<&'static Learned> {
    if IN_ENGLISH.get() { None } else { run::words() }
}

/// What `say` says in English, whatever the user reads: for a log, a file, another program.
pub fn in_english<T>(say: impl FnOnce() -> T) -> T {
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            IN_ENGLISH.set(self.0);
        }
    }
    let _before = Before(IN_ENGLISH.replace(true));
    say()
}

/// `words`, such as the name of a kind of moment, as they read inside a sentence: in small letters,
/// but for German, which writes a noun large wherever it stands.
pub fn inside(words: &str) -> String {
    if language() == "de" { words.to_owned() } else { words.to_lowercase() }
}

/// The user's language, `de`: for a server that answers in it. For words there is [`t!`].
pub fn language() -> String {
    in_use().map_or_else(|| "en".to_owned(), |own| own.words.language.clone())
}

#[doc(hidden)]
pub fn say(source: &'static Source) -> &'static str {
    in_use().and_then(|own| own.message(source)).unwrap_or(source.english)
}

#[doc(hidden)]
pub fn say_with(source: &'static Source, values: &[(&str, Value<'_>)]) -> String {
    let theirs = in_use().and_then(|own| Some((own.message(source)?, &own.signs)));
    let (message, signs) = theirs.unwrap_or((source.english, &ENGLISH));
    let given = |name: &str| {
        let (_, value) = values.iter().find(|(own, _)| *own == name)?;
        Some(value.0.clone())
    };
    match Message::parse(message) {
        Ok(message) => message.write(&given, signs),
        // `backspin test` names it, and English did compile.
        Err(_) => message.to_owned(),
    }
}

/// `value` with its thousands parted: `12,480`, `12.480`.
pub fn integer(value: i64) -> String {
    grouped(&value.to_string())
}

/// `value` rounded to `places` decimals, with its thousands parted: `1,234.5`, `1.234,5`.
pub fn decimal(value: f64, places: usize) -> String {
    grouped(&format!("{value:.places$}"))
}

/// What stands between a number and its decimals in the user's language.
pub(crate) fn point() -> char {
    in_use().map_or(ENGLISH.decimal, |own| own.signs.decimal)
}

fn grouped(digits: &str) -> String {
    backspin_words::grouped(digits, in_use().map_or(&ENGLISH, |own| &own.signs))
}

/// A message by its name, said when asked: `const TITLE: Text = text!("title");`. It fits a
/// `const` table and a [`crate::State`].
#[derive(Clone, Copy)]
pub struct Text(#[doc(hidden)] pub &'static Source);

impl Text {
    /// Its words in the user's language.
    pub fn get(self) -> &'static str {
        say(self.0)
    }

    /// Its words in English, whatever the user reads: for what is kept with a clip or sent on.
    pub const fn in_english(self) -> &'static str {
        self.0.english
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Self) -> bool {
        (self.0.of, self.0.key) == (other.0.of, other.0.key)
    }
}

impl Eq for Text {}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Text({})", self.0.key)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.get())
    }
}

impl From<Text> for String {
    fn from(text: Text) -> Self {
        text.get().to_owned()
    }
}

/// A value for a message ([`t!`]): text, a whole number, a `bool` for a `select`, a [`Text`], or
/// [`Value::decimal`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value<'a>(Given<'a>);

impl Value<'_> {
    /// `value` rounded to `places` decimals.
    pub fn decimal(value: f64, places: usize) -> Self {
        Self(Given::Number(Cow::Owned(format!("{value:.places$}"))))
    }
}

/// What `t!` takes for a value of a message. It only looks at it, as `format!` does.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no value for a message",
    label = "neither words nor a whole number",
    note = "a message takes text, a whole number, a `bool` for a `select`, a `Text`, or \
            `Value::decimal(1.234, 2)`; anything else with `.to_string()`"
)]
pub trait AsValue {
    fn as_value(&self) -> Value<'_>;
}

impl<T: AsValue + ?Sized> AsValue for &T {
    fn as_value(&self) -> Value<'_> {
        T::as_value(self)
    }
}

impl AsValue for str {
    fn as_value(&self) -> Value<'_> {
        Value::from(self)
    }
}

impl AsValue for String {
    fn as_value(&self) -> Value<'_> {
        Value::from(self.as_str())
    }
}

impl AsValue for Cow<'_, str> {
    fn as_value(&self) -> Value<'_> {
        Value::from(&**self)
    }
}

impl AsValue for Value<'_> {
    fn as_value(&self) -> Value<'_> {
        self.clone()
    }
}

macro_rules! copies {
    ($($own:ty),+) => {$(
        impl AsValue for $own {
            fn as_value(&self) -> Value<'_> {
                Value::from(*self)
            }
        }
    )+};
}
copies!(bool, Text, u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

impl<'a> From<&'a str> for Value<'a> {
    fn from(text: &'a str) -> Self {
        Self(Given::Text(Cow::Borrowed(text)))
    }
}

impl<'a> From<&'a String> for Value<'a> {
    fn from(text: &'a String) -> Self {
        Self::from(text.as_str())
    }
}

impl From<String> for Value<'_> {
    fn from(text: String) -> Self {
        Self(Given::Text(Cow::Owned(text)))
    }
}

impl From<bool> for Value<'_> {
    /// `true` or `false`, for a `select`.
    fn from(is: bool) -> Self {
        Self(Given::Text(Cow::Borrowed(if is { "true" } else { "false" })))
    }
}

impl From<Text> for Value<'_> {
    fn from(text: Text) -> Self {
        Self(Given::Said(Cow::Borrowed(text.get())))
    }
}

macro_rules! numbers {
    ($($number:ty),+) => {$(
        impl From<$number> for Value<'_> {
            fn from(value: $number) -> Self {
                Self(Given::Number(Cow::Owned(value.to_string())))
            }
        }
    )+};
}
numbers!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

/// The languages of a test: the files where they are written.
#[cfg(not(target_arch = "wasm32"))]
mod files {
    use std::collections::{BTreeMap, HashMap};
    use std::path::Path;
    use std::sync::{Mutex, PoisonError};

    use super::{Source, without_quotes};

    type File = &'static BTreeMap<String, String>;

    /// By the crate's folder and the language. A test reads each once and ends.
    static READ: Mutex<Option<HashMap<(String, String), File>>> = Mutex::new(None);

    pub(super) fn message(source: &Source, language: &str) -> Option<&'static str> {
        let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (source.folder.to_owned(), language.to_owned());
        let file = read.get_or_insert_default().entry(key).or_insert_with(|| {
            let file = Path::new(source.folder).join("locales").join(format!("{language}.json"));
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let mut messages = backspin_words::read(&text).unwrap_or_default();
            messages.values_mut().for_each(without_quotes);
            Box::leak(Box::new(messages))
        });
        file.get(source.key).map(String::as_str)
    }
}
