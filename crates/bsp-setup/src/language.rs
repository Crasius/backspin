//! The language of the setup's window: the one the user chose in the app, else Windows' own.
//!
//! The settings file is only looked at. The app's own load (`bsp_store::settings_file`) puts a file
//! it cannot read aside and tells the user, which a setup before it would take from it.

use std::fs;
use std::path::Path;

use bsp_i18n::Language;
use bsp_model::settings::LanguageChoice;
use serde_json::Value;

/// The language `settings_file` names; `system`, Windows' own, without a file or a choice in it.
pub fn of_the_user(settings_file: &Path, system: &'static Language) -> &'static Language {
    let settings: Option<Value> =
        fs::read(settings_file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let tag =
        settings.as_ref().and_then(|settings| settings.pointer("/general/language")?.as_str());
    tag.map_or(LanguageChoice::System, |tag| LanguageChoice::from(tag.to_owned())).over(system)
}

#[cfg(test)]
mod tests {
    use bsp_i18n::LANGUAGES;

    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn the_window_speaks_the_apps_choice_or_else_windows_language() {
        let [english, german, ..] = &LANGUAGES;
        let dir = TestDir::new("language");
        let file = dir.path().join("settings.json");
        assert_eq!(of_the_user(&file, german), german, "before the first install");
        for (written, spoken) in [
            (r#"{"general":{"language":"en"}}"#, english),
            (r#"{"general":{"language":"system"}}"#, german),
            (r#"{"general":{}}"#, german),
            ("{", german),
        ] {
            fs::write(&file, written).unwrap();
            assert_eq!(of_the_user(&file, german), spoken, "{written}");
            assert_eq!(fs::read_to_string(&file).unwrap(), written, "the file stays");
        }
    }
}
