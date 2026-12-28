//! The app's own choices: how it starts, looks and sounds, its GPU and its language.

use bsp_i18n::Language;
use serde::{Deserialize, Serialize};

use super::GpuChoice;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub start_with_windows: bool,
    /// The short sound after a saved clip (the only feedback while a game runs).
    pub clip_sound: bool,
    /// The chosen GPU; `None` is the GPU that renders the game. Its vendor alone decides the
    /// encoder (no choice).
    #[serde(alias = "gpu_luid")]
    pub gpu: Option<GpuChoice>,
    pub theme: Theme,
    pub language: LanguageChoice,
}

/// The language the user chose, in the file as `system` or the language's tag. A tag this build
/// does not speak reads as `system`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum LanguageChoice {
    /// The first language of the Windows list the app speaks.
    #[default]
    System,
    Of(&'static Language),
}

impl LanguageChoice {
    const SYSTEM: &str = "system";

    /// The language it means where Windows' own is `system` (`bsp_i18n::system_language`).
    pub const fn over(self, system: &'static Language) -> &'static Language {
        match self {
            Self::System => system,
            Self::Of(language) => language,
        }
    }
}

impl From<String> for LanguageChoice {
    fn from(tag: String) -> Self {
        Language::of_tag(&tag).map_or(Self::System, Self::Of)
    }
}

impl From<LanguageChoice> for String {
    fn from(choice: LanguageChoice) -> Self {
        match choice {
            LanguageChoice::System => LanguageChoice::SYSTEM,
            LanguageChoice::Of(language) => language.tag,
        }
        .to_owned()
    }
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            clip_sound: true,
            gpu: None,
            theme: Theme::Dark,
            language: LanguageChoice::System,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn the_language_is_kept_by_its_tag_and_an_unknown_one_follows_windows() {
        let load = |tag: &str| {
            let file = format!(r#"{{"general":{{"language":"{tag}"}}}}"#);
            serde_json::from_str::<Settings>(&file).unwrap()
        };
        let [english, german, ..] = &bsp_i18n::LANGUAGES;
        let chosen = load("de");
        assert_eq!(chosen.general.language, LanguageChoice::Of(german));
        assert_eq!(chosen.general.language.over(english), german);
        let text = serde_json::to_string(&chosen).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), chosen);
        assert_eq!(load("tlh").general.language, LanguageChoice::System);
        assert_eq!(load("system").general.language.over(german), german);
    }
}
