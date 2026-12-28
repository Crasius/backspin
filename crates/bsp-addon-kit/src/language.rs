//! The language an add-on speaks: the app's.
//!
//! - **At the start** ([`start`]) it is the choice in the app's settings file, which the program
//!   has read by then; without one, the language of Windows.
//! - **The app says its own** with `Hello` and with `SetLanguage` when the user switches it, and
//!   [`heard`] takes it over on the pipe's thread, before anything answers the message.
//! - **What was said before** is said again. An answer is words of that moment, but the status,
//!   the cards' slots and an open view stand until they change. The control thread builds the
//!   first two anew in the round every message starts and sends what differs, and once the round
//!   has said them it has the open views drawn again ([`Said`],
//!   `crate::view::OpenView::draw_again`). So whatever a program keeps from round to round keeps
//!   its cause (`bsp_i18n::Kept`), never finished words.

use bsp_addon::message::ToAddon;
use bsp_i18n::{Language, language, set_language};
use bsp_model::settings::Settings;

/// Speaks the language `settings` choose, where Windows' own is `system` (module doc).
pub fn start(settings: &Settings, system: &'static Language) {
    set_language(settings.general.language.over(system));
}

/// Takes over the language `message` brings (module doc); one this build does not know leaves the
/// language as it is.
pub fn heard(message: &ToAddon) {
    let tag = match message {
        ToAddon::Hello { language, .. } => language.as_deref(),
        ToAddon::SetLanguage { tag } => Some(tag.as_str()),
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
    fn the_language_is_the_settings_then_the_apps_word() {
        let [english, german, ..] = &LANGUAGES;
        let hello = |language: Option<&str>| ToAddon::Hello {
            contracts: Vec::new(),
            base_version: String::new(),
            language: language.map(str::to_owned),
        };
        start(&Settings::default(), german);
        assert_eq!(language(), german, "without a choice: Windows' own");
        let mut said = Said::now();
        heard(&hello(None));
        assert!(!said.changes(), "an app from before languages says none");
        heard(&hello(Some("de")));
        assert!(!said.changes(), "the same one is no switch");
        heard(&ToAddon::SetLanguage { tag: "en".to_owned() });
        assert_eq!(language(), english);
        assert!(said.changes() && !said.changes(), "one round draws the views again");
        heard(&ToAddon::SetLanguage { tag: "tlh".to_owned() });
        assert_eq!(language(), english, "an unknown one changes nothing");
    }
}
