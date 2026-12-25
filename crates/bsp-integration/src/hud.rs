//! A game's screen rules (`GameSource::ScreenRules`, rule `detect`): one shipped HUD profile per
//! HUD language the game supports, compiled into the binary (rule `desktop`, Network).
//!
//! - **Per language.** A HUD shows words in the language the game is set to, so its text masks
//!   and the widths of its words differ per language (`ELIMINATED`, `AUSGESCHALTET`). Each
//!   language is a folder `hud/<code>/` of the game's crate with its own `profile.json`,
//!   `manifest.json` and masks, made and measured on its own (rule `detect`, DT-06, DT-08).
//! - **The choice.** The user's choice (`IntegrationSettings::language`) picks one; a game with
//!   one language needs none, and a choice of a language the game no longer ships falls back to
//!   its first ([`HudDef::language`]).
//! - **Bytes, not types.** A language hands its files as bytes ([`HudLanguage::files`]);
//!   `bsp-detect` reads and checks them (`Profile::from_files`), so a game crate never links the
//!   detector.

/// A game's HUD profiles (module doc).
#[derive(Debug)]
pub struct HudDef {
    /// Its languages, the default first.
    pub languages: &'static [HudLanguage],
}

impl HudDef {
    /// The language of `code`; its first language when `code` is `None` or not shipped.
    pub fn language(&self, code: Option<&str>) -> Option<&'static HudLanguage> {
        let chosen = code.and_then(|code| self.languages.iter().find(|l| l.code == code));
        chosen.or(self.languages.first())
    }

    /// Its language for the game's own language `code` (`en-US` finds `en`,
    /// [`crate::language::is_language`]); `None` when it ships none for it.
    pub fn for_game_language(&self, code: &str) -> Option<&'static HudLanguage> {
        self.languages.iter().find(|language| crate::language::is_language(code, language.code))
    }
}

/// One HUD language's profile (module doc, Per language).
#[derive(Debug)]
pub struct HudLanguage {
    /// The game's language setting as a short code (`en`, `de`): the folder name and the
    /// settings value.
    pub code: &'static str,
    /// Every file of `hud/<code>/` by file name.
    pub files: &'static [(&'static str, &'static [u8])],
}

impl HudLanguage {
    /// The language's name in the settings ("English"); the code itself for the profile of every
    /// language (`any`).
    pub fn name(&self) -> &'static str {
        crate::language::language_name(self.code).unwrap_or(self.code)
    }
}

/// A [`HudLanguage`] of the calling crate's `hud/<code>/` folder: `hud_language!("en",
/// ["profile.json", "manifest.json", "eliminated.png"])`.
#[macro_export]
macro_rules! hud_language {
    ($code:literal, [$($file:literal),+ $(,)?]) => {
        $crate::HudLanguage {
            code: $code,
            files: &[$((
                $file,
                include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/hud/", $code, "/", $file)),
            )),+],
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: HudLanguage = HudLanguage { code: "en", files: &[] };
    const DE: HudLanguage = HudLanguage { code: "de", files: &[] };

    #[test]
    fn the_choice_picks_a_shipped_language_and_falls_back_to_the_first() {
        let hud = HudDef { languages: &[EN, DE] };
        let code = |choice| hud.language(choice).map(|language| language.code);
        assert_eq!(code(None), Some("en"));
        assert_eq!(code(Some("de")), Some("de"));
        assert_eq!(code(Some("fr")), Some("en"), "no longer shipped");
        assert_eq!(HudDef { languages: &[] }.language(None).map(|l| l.code), None);
        let found = |game: &str| hud.for_game_language(game).map(|language| language.code);
        assert_eq!((found("de-AT"), found("en"), found("fr")), (Some("de"), Some("en"), None));
    }
}
