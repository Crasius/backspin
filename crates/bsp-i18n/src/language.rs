//! The languages the app speaks and the one in use.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::platform;

/// Who translated a language, as About names them.
#[derive(Debug, PartialEq, Eq)]
pub struct Translator {
    /// The name they chose to be credited by.
    pub name: &'static str,
    /// The site their page is on, as About's button says it.
    pub site: &'static str,
    /// Their page, which the button opens in the browser.
    pub url: &'static str,
}

/// One language of the app.
#[derive(Debug, PartialEq, Eq)]
pub struct Language {
    /// Its BCP 47 tag, the name of its files and of the choice in the settings file.
    pub tag: &'static str,
    /// Its name in itself, so a reader finds it whatever language the app shows.
    pub name: &'static str,
    /// What parts a number's whole from its fraction.
    pub decimal: char,
    /// What parts a number's thousands.
    pub group: char,
    /// Whether a noun keeps its capital inside a sentence ([`inside`]).
    pub capital_nouns: bool,
    /// Who contributed the translation; `None` for the app's own.
    pub translator: Option<Translator>,
}

/// Every language of the app; the first is the source the others are translated from.
pub static LANGUAGES: [Language; 3] = [
    Language {
        tag: "en",
        name: "English",
        decimal: '.',
        group: ',',
        capital_nouns: false,
        translator: None,
    },
    Language {
        tag: "de",
        name: "Deutsch",
        decimal: ',',
        group: '.',
        capital_nouns: true,
        translator: None,
    },
    // The signs of the Spanish of Mexico, Central America and the Caribbean.
    Language {
        tag: "es",
        name: "Español",
        decimal: '.',
        group: ',',
        capital_nouns: false,
        translator: Some(Translator {
            name: "Nolardz",
            site: "GitHub",
            url: "https://github.com/Nolardz",
        }),
    },
];

/// The place of the language in use in [`LANGUAGES`]. It guards no other memory, so relaxed
/// ordering is enough: a frame that reads the old value is drawn again after the switch.
static IN_USE: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Whether this thread says everything in English for now ([`in_english`]).
    static ENGLISH: Cell<bool> = const { Cell::new(false) };
}

impl Language {
    /// The language of `tag`, by its whole tag or else by its first part: `de-AT` is German.
    pub fn of_tag(tag: &str) -> Option<&'static Self> {
        let is = |wanted: &str| LANGUAGES.iter().find(|has| has.tag.eq_ignore_ascii_case(wanted));
        is(tag).or_else(|| is(tag.split(['-', '_']).next()?))
    }

    pub(crate) fn place(&self) -> usize {
        LANGUAGES.iter().position(|has| has.tag == self.tag).unwrap_or(0)
    }
}

/// The language in use.
pub fn language() -> &'static Language {
    let [source, ..] = &LANGUAGES;
    if ENGLISH.get() {
        return source;
    }
    LANGUAGES.get(IN_USE.load(Ordering::Relaxed)).unwrap_or(source)
}

/// Says everything from now on in `language`; whether that is another one than before. The
/// caller wakes what shows words (the app asks for one frame).
pub fn set_language(language: &'static Language) -> bool {
    let place = language.place();
    IN_USE.swap(place, Ordering::Relaxed) != place
}

/// What `say` says in English, whatever language is in use: words that a file name, another
/// computer or a comparison keeps. Only this thread's words, and only until `say` returns.
pub fn in_english<T>(say: impl FnOnce() -> T) -> T {
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            ENGLISH.set(self.0);
        }
    }
    let _before = Before(ENGLISH.replace(true));
    say()
}

/// The first language of the user's Windows list the app speaks, else English.
pub fn system_language() -> &'static Language {
    let [source, ..] = &LANGUAGES;
    platform::preferred_tags().iter().find_map(|tag| Language::of_tag(tag)).unwrap_or(source)
}

/// `words` as they read inside a sentence: in lower case where the language in use writes nouns
/// so, unchanged where nouns keep their capital.
pub fn inside(words: &str) -> String {
    if language().capital_nouns { words.to_owned() } else { words.to_lowercase() }
}
