//! Languages and the settings files games keep them in: the pure pieces a game's
//! [`crate::HudNeeds`] reads its language with, and the names the settings show.
//!
//! - **One code for every source.** A read answers with a language tag of the form the HUD
//!   folders use (`en`, `de`, `pt-BR`, `zh-CN`): an Unreal culture is one already, a Steam
//!   language name maps through [`steam_language`], Valve's own table.
//! - **Pure helpers for the file kinds** the games use: an INI value ([`ini_value`]), the
//!   language of a Steam app manifest ([`steam_manifest_language`]) and the libraries of
//!   Steam's `libraryfolders.vdf` ([`steam_library_paths`]). None of them opens a file.

use bsp_i18n::{Text, text};

/// Steam's API language names and their codes (Valve, "Languages Supported on Steam", the API
/// and Web API language codes; `docs/games.md`, Game languages).
const STEAM_LANGUAGES: &[(&str, &str)] = &[
    ("arabic", "ar"),
    ("bulgarian", "bg"),
    ("schinese", "zh-CN"),
    ("tchinese", "zh-TW"),
    ("czech", "cs"),
    ("danish", "da"),
    ("dutch", "nl"),
    ("english", "en"),
    ("finnish", "fi"),
    ("french", "fr"),
    ("german", "de"),
    ("greek", "el"),
    ("hungarian", "hu"),
    ("indonesian", "id"),
    ("italian", "it"),
    ("japanese", "ja"),
    ("koreana", "ko"),
    ("malay", "ms"),
    ("norwegian", "no"),
    ("polish", "pl"),
    ("portuguese", "pt"),
    ("brazilian", "pt-BR"),
    ("romanian", "ro"),
    ("russian", "ru"),
    ("spanish", "es"),
    ("latam", "es-419"),
    ("swedish", "sv"),
    ("thai", "th"),
    ("turkish", "tr"),
    ("ukrainian", "uk"),
    ("vietnamese", "vi"),
];

/// Language names by code, for a sentence about a language no HUD profile has: Steam's
/// languages and the Unreal cultures of Chinese.
const NAMES: &[(&str, Text)] = &[
    ("ar", text!("languages.arabic")),
    ("bg", text!("languages.bulgarian")),
    ("cs", text!("languages.czech")),
    ("da", text!("languages.danish")),
    ("de", text!("languages.german")),
    ("el", text!("languages.greek")),
    ("en", text!("languages.english")),
    ("es", text!("languages.spanish")),
    ("es-419", text!("languages.latin_american_spanish")),
    ("fi", text!("languages.finnish")),
    ("fr", text!("languages.french")),
    ("hu", text!("languages.hungarian")),
    ("id", text!("languages.indonesian")),
    ("it", text!("languages.italian")),
    ("ja", text!("languages.japanese")),
    ("ko", text!("languages.korean")),
    ("ms", text!("languages.malay")),
    ("nl", text!("languages.dutch")),
    ("no", text!("languages.norwegian")),
    ("pl", text!("languages.polish")),
    ("pt", text!("languages.portuguese")),
    ("pt-BR", text!("languages.brazilian_portuguese")),
    ("ro", text!("languages.romanian")),
    ("ru", text!("languages.russian")),
    ("sv", text!("languages.swedish")),
    ("th", text!("languages.thai")),
    ("tr", text!("languages.turkish")),
    ("uk", text!("languages.ukrainian")),
    ("vi", text!("languages.vietnamese")),
    ("zh-CN", text!("languages.simplified_chinese")),
    ("zh-Hans", text!("languages.simplified_chinese")),
    ("zh-TW", text!("languages.traditional_chinese")),
    ("zh-Hant", text!("languages.traditional_chinese")),
];

/// The code of Steam's API language name `name` (`english`, `koreana`); `None` for a name
/// Valve's table does not list.
pub fn steam_language(name: &str) -> Option<&'static str> {
    let name = name.trim();
    STEAM_LANGUAGES
        .iter()
        .find(|(steam, _)| steam.eq_ignore_ascii_case(name))
        .map(|(_, code)| *code)
}

/// The name of the language `code`: of the code itself, else of its first part
/// (`de-DE` is German); `None` for a language the table does not know.
pub fn language_name(code: &str) -> Option<&'static str> {
    let find = |code: &str| {
        NAMES.iter().find(|(known, _)| known.eq_ignore_ascii_case(code)).map(|(_, name)| name.get())
    };
    find(code).or_else(|| find(primary(code)))
}

/// Whether the game's language `code` is the HUD language `hud`: the same tag, or a regional
/// form of a HUD language without a region (`en-US` is `en`), compared without case.
pub fn is_language(code: &str, hud: &str) -> bool {
    code.eq_ignore_ascii_case(hud)
        || (!hud.contains('-') && primary(code).eq_ignore_ascii_case(hud))
}

/// The first part of a language tag (`de` of `de-DE`, of `de_DE` too).
fn primary(code: &str) -> &str {
    code.split(['-', '_']).next().unwrap_or(code)
}

/// The value of `key` in `[section]` of the INI text `text`, both compared without case, its
/// spaces trimmed; `None` when the section or the key is missing or the value is empty.
pub fn ini_value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            inside = name.trim().eq_ignore_ascii_case(section);
            continue;
        }
        let Some((name, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        if inside && name.trim().eq_ignore_ascii_case(key) && !value.is_empty() {
            return Some(value);
        }
    }
    None
}

/// Steam's language of the game whose app manifest's text is `text`: `"language"` in its
/// `"UserConfig"` block, the player's choice under the game's Properties, Language, as a code
/// ([`steam_language`]); `None` when the manifest names none Valve's table knows.
pub fn steam_manifest_language(text: &str) -> Option<&'static str> {
    // The names of the blocks around the next token, outermost first.
    let mut blocks: Vec<&str> = Vec::new();
    let mut last: Option<&str> = None;
    for token in vdf_tokens(text) {
        match token {
            Token::Open => blocks.push(last.take().unwrap_or("")),
            Token::Close => {
                blocks.pop();
                last = None;
            }
            Token::Text(word) => match last.take() {
                Some(key) => {
                    let in_user_config = matches!(
                        blocks.as_slice(),
                        [_, block] if block.eq_ignore_ascii_case("UserConfig")
                    );
                    if in_user_config && key.eq_ignore_ascii_case("language") {
                        return steam_language(word);
                    }
                }
                None => last = Some(word),
            },
        }
    }
    None
}

/// The library folders of Steam's `libraryfolders.vdf` text `text`: every `"path"` value, its
/// doubled backslashes undone, in the file's order.
pub fn steam_library_paths(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut last: Option<&str> = None;
    for token in vdf_tokens(text) {
        match token {
            Token::Text(word) => match last.take() {
                Some(key) if key.eq_ignore_ascii_case("path") => {
                    paths.push(word.replace("\\\\", "\\"));
                }
                Some(_) => {}
                None => last = Some(word),
            },
            Token::Open | Token::Close => last = None,
        }
    }
    paths
}

/// One token of Valve's `KeyValues` text.
enum Token<'a> {
    Open,
    Close,
    Text(&'a str),
}

/// The tokens of Valve's `KeyValues` text: braces and quoted strings; `//` comments and unquoted
/// words are skipped.
fn vdf_tokens(text: &str) -> impl Iterator<Item = Token<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        loop {
            rest = rest.trim_start();
            let mut chars = rest.chars();
            let first = chars.next()?;
            match first {
                '{' => {
                    rest = chars.as_str();
                    return Some(Token::Open);
                }
                '}' => {
                    rest = chars.as_str();
                    return Some(Token::Close);
                }
                '"' => {
                    let body = chars.as_str();
                    let end = quoted_end(body);
                    let word = body.get(..end).unwrap_or(body);
                    rest = body.get(end + 1..).unwrap_or("");
                    return Some(Token::Text(word));
                }
                _ => {
                    let end = rest.find(['\n', '"', '{', '}']).unwrap_or(rest.len());
                    let skipped = if rest.starts_with("//") {
                        rest.find('\n').unwrap_or(rest.len())
                    } else {
                        end.max(first.len_utf8())
                    };
                    rest = rest.get(skipped..).unwrap_or("");
                }
            }
        }
    })
}

/// Where the quoted string `body` (after its opening quote) ends: its closing quote, a quote
/// after a backslash not counted; the text's end when it has none.
fn quoted_end(body: &str) -> usize {
    let mut escaped = false;
    for (at, c) in body.char_indices() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return at,
            _ => escaped = false,
        }
    }
    body.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#""AppState"
{
	"appid"		"2807960"
	"name"		"Battlefield™ 6"
	"InstalledDepots"
	{
		"2807961"
		{
			"manifest"		"1"
		}
	}
	"UserConfig"
	{
		"language"		"german"
	}
	"MountedConfig"
	{
		"language"		"english"
	}
}
"#;

    #[test]
    fn a_steam_manifest_names_the_language_the_owner_chose_for_the_game() {
        assert_eq!(steam_manifest_language(MANIFEST), Some("de"), "UserConfig, not MountedConfig");
        let without = MANIFEST.replace(r#""language"		"german""#, "");
        assert_eq!(steam_manifest_language(&without), None, "no choice in UserConfig");
        let unknown = MANIFEST.replace("german", "klingon");
        assert_eq!(steam_manifest_language(&unknown), None, "a name Valve does not list");
        assert_eq!(steam_manifest_language(""), None);
        assert_eq!(steam_manifest_language(r#""AppState" { "UserConfig" { "language" "#), None);
    }

    #[test]
    fn steam_libraries_are_read_with_their_backslashes_undone() {
        let text = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"apps" { "228980" "1" }
	}
	// a comment
	"1" { "path" "D:\\SteamLibrary" }
}"#;
        let paths = steam_library_paths(text);
        assert_eq!(paths, [r"C:\Program Files (x86)\Steam", r"D:\SteamLibrary"]);
        assert_eq!(steam_library_paths("not a vdf {"), Vec::<String>::new());
    }

    #[test]
    fn an_ini_value_is_found_in_its_section_only() {
        let text = "[Other]\r\nCulture=fr\r\n[Internationalization]\r\n Culture = de-DE \r\n";
        assert_eq!(ini_value(text, "internationalization", "culture"), Some("de-DE"));
        assert_eq!(
            ini_value("[Internationalization]\nCulture=\n", "Internationalization", "Culture"),
            None
        );
        assert_eq!(ini_value("Culture=en", "Internationalization", "Culture"), None, "no section");
    }

    #[test]
    fn codes_match_their_regional_forms_and_have_names() {
        assert!(
            is_language("en", "en") && is_language("en-US", "en") && is_language("EN_gb", "en")
        );
        assert!(
            !is_language("de", "en")
                && !is_language("pt", "pt-BR")
                && !is_language("pt-PT", "pt-BR")
        );
        assert_eq!(steam_language("koreana"), Some("ko"));
        assert_eq!(language_name("de-DE"), Some("German"));
        assert_eq!(language_name("zh-Hans"), Some("Simplified Chinese"));
        assert_eq!(language_name("tlh"), None);
        for (_, code) in STEAM_LANGUAGES {
            assert!(language_name(code).is_some(), "{code} has a name");
        }
    }
}
