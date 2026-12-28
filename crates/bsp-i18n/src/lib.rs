//! The app's languages. Every crate that shows words keeps them in `locales/<tag>.json`, one file
//! per language, and names the languages it brings with [`catalog!`]; the code says a key, and the
//! language in use decides the words. An add-on or a game is a crate like any other, so it brings
//! its own files and nothing outside it changes.
//!
//! - **The files** are nested objects of messages; a key is the path to one (`"delete.title"`).
//!   They are compiled into the program, so no missing or edited file can leave it without words.
//! - **A message** is ICU's message format, the syntax Angular, React (`FormatJS`) and most translation tools
//!   share: `{name}` for a value, `{count, plural, one {# clip} other {# clips}}` for an amount,
//!   `select` for a choice (module [`message`]). Which amounts are `one`, `few` or `many` comes
//!   from Unicode's plural rules, so a language with four forms needs no code.
//! - **[`t!`] says a message now**: `t!("save")` borrows the words for good and allocates nothing,
//!   `t!("clips", count = 3)` writes them with its values. The app draws every frame from scratch,
//!   so a word said with `t!` while drawing follows a switch of the language with the next frame.
//! - **[`text!`] names a message for later**: a [`Text`] fits a `const` table and says its words
//!   when asked ([`Text::get`]). Words kept across frames (a cache, a state built once) store a
//!   [`Text`] or are built again when [`language()`] differs from the one they were built in.
//! - **[`kept!`] keeps a message with its values** ([`Kept`]): a cause that is told again and
//!   again, in the language in use each time and in English to the log.
//! - **One language per process** ([`set_language`]), an atomic every thread reads. It starts as
//!   English and moves only when the program says so, so a test reads English on every machine.
//! - **What is missing** falls back to English, then to the key itself; neither ships, because
//!   the test [`catalog!`] adds to its crate compares the files with each other and with the code
//!   (module `check`).
//!
//! **A new language** is one row in [`LANGUAGES`], a `<tag>.json` beside each `en.json` and its
//! tag in the crates' [`catalog!`] lines. A crate without it reads English there.
//!
//! **Bound**: a catalog reads a language's file on first use and keeps it, at most one per entry
//! of [`LANGUAGES`]; a language nobody chose costs no memory.

mod catalog;
#[cfg(any(test, feature = "test-support"))]
pub mod check;
mod kept;
mod language;
pub mod message;
mod number;
mod platform;

pub use catalog::{Catalog, Text};
pub use kept::Kept;
pub use language::{
    LANGUAGES, Language, Translator, in_english, inside, language, set_language, system_language,
};
pub use message::Value;
pub use number::{decimal, integer};

/// Brings the calling crate's languages in: `catalog!("en", "de");` in the crate root reads
/// `locales/en.json` and `locales/de.json` beside `src/`, for [`t!`] and [`text!`] in the crate.
/// English is the source and always first. It also adds the test that checks the files.
#[macro_export]
macro_rules! catalog {
    ("en" $(, $tag:literal)* $(,)?) => {
        /// This crate's words in every language it brings (`bsp_i18n`).
        pub(crate) static WORDS: $crate::Catalog = $crate::Catalog::new(&[
            ("en", include_str!("../locales/en.json")),
            $(($tag, include_str!(concat!("../locales/", $tag, ".json"))),)*
        ]);

        #[cfg(test)]
        mod locales {
            #[test]
            fn every_language_says_what_the_code_asks_for() {
                $crate::check::assert_complete(&super::WORDS);
            }
        }
    };
}

/// The words of a key of the calling crate's catalog, in the language in use: a `&'static str`
/// without values, a `String` with them (`t!("clips", count)`, `t!("clips", count = list.len())`).
#[expect(clippy::crate_in_macro_def, reason = "the words are those of the crate that calls")]
#[macro_export]
macro_rules! t {
    ($key:literal $(,)?) => {
        crate::WORDS.say($key)
    };
    ($key:literal, $($args:tt)+) => {
        crate::WORDS.say_with($key, $crate::args!([] $($args)+))
    };
}

/// A key of the calling crate's catalog as a [`Text`], for a `const` table or a kept state.
#[expect(clippy::crate_in_macro_def, reason = "the words are those of the crate that calls")]
#[macro_export]
macro_rules! text {
    ($key:literal) => {
        $crate::Text::new(&crate::WORDS, $key)
    };
}

/// A message of the calling crate's catalog with its values as a [`Kept`], written like [`t!`].
#[macro_export]
macro_rules! kept {
    ($key:literal $(,)?) => {
        $crate::Kept::from($crate::text!($key))
    };
    ($key:literal, $($args:tt)+) => {
        $crate::Kept::new($crate::text!($key), $crate::args!([] $($args)+))
    };
}

/// The values of [`t!`]: `name = value` or a variable of that name.
#[doc(hidden)]
#[macro_export]
macro_rules! args {
    ([$($done:tt)*] $name:ident = $value:expr, $($rest:tt)+) => {
        $crate::args!([$($done)* (stringify!($name), $crate::Value::from($value)),] $($rest)+)
    };
    ([$($done:tt)*] $name:ident = $value:expr $(,)?) => {
        &[$($done)* (stringify!($name), $crate::Value::from($value))]
    };
    ([$($done:tt)*] $name:ident, $($rest:tt)+) => {
        $crate::args!([$($done)* (stringify!($name), $crate::Value::from($name)),] $($rest)+)
    };
    ([$($done:tt)*] $name:ident $(,)?) => {
        &[$($done)* (stringify!($name), $crate::Value::from($name))]
    };
}

#[cfg(test)]
mod tests;
