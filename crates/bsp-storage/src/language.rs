//! The language a storage speaks: the app's.
//!
//! - **The app says its own** with `Hello` and with `SetLanguage` when the user switches it, and
//!   [`heard`] takes it over on the pipe's thread, before anything answers the message.
//! - **What was said before** is said again. An answer is words of that moment, but the status,
//!   the cards' slots and the state the host tells stand until they change. The control thread
//!   builds them anew in the round every message starts and sends what differs ([`Said`]). So
//!   whatever is kept from round to round keeps its cause (`bsp_i18n::Kept`), never finished words.

use bsp_i18n::{Language, language, set_language};
use bsp_ipc::storage::message::ToStorage;

/// Takes over the language `message` brings (module doc); one this build does not know leaves the
/// language as it is.
pub fn heard(message: &ToStorage) {
    let tag = match message {
        ToStorage::Hello { language, .. } => language.as_deref(),
        ToStorage::SetLanguage { tag } => Some(tag.as_str()),
        _ => None,
    };
    if let Some(language) = tag.and_then(Language::of_tag) {
        set_language(language);
    }
}

/// The language the control thread's last round spoke (module doc).
pub struct Said(&'static Language);

impl Said {
    /// A control thread that starts now.
    pub fn now() -> Self {
        Self(language())
    }

    /// Whether the round that is about to say its words does so in another language than the last
    /// one. Asked before them: a switch in the middle of a round belongs to the next.
    pub fn changes(&mut self) -> bool {
        let before = std::mem::replace(&mut self.0, language());
        before != self.0
    }
}

#[cfg(test)]
mod tests {
    use bsp_i18n::LANGUAGES;

    use super::*;

    #[test]
    fn the_language_is_the_apps_word() {
        let [english, german, ..] = &LANGUAGES;
        let hello = |language: Option<&str>| ToStorage::Hello {
            version: bsp_ipc::storage::VERSION,
            base_version: String::new(),
            language: language.map(str::to_owned),
        };
        set_language(german);
        let mut said = Said::now();
        heard(&hello(Some("de")));
        assert!(!said.changes(), "the same one is no switch");
        heard(&ToStorage::SetLanguage { tag: "en".to_owned() });
        assert_eq!(language(), english);
        assert!(said.changes() && !said.changes(), "one round says everything again");
        heard(&ToStorage::SetLanguage { tag: "tlh".to_owned() });
        assert_eq!(language(), english, "an unknown one changes nothing");
    }
}
