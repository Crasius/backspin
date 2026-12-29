//! What a HUD game's screen rules need of the game's own settings, and where the game keeps them
//! (`docs/games.md`, per game): one declaration per game ([`HudNeeds`]), next to its
//! HUD languages.
//!
//! - **The language.** The rules read the words of one HUD language per shipped profile
//!   ([`crate::HudDef::languages`]); a game set to another language makes no auto clips.
//!   [`HudNeeds::language`] says where the game keeps the language it is set to.
//! - **The colours.** A profile reads some HUD elements by colour; whether it needs the game's
//!   default colours, which the game's colour-blind modes change, is decided from the profile's
//!   classes and what was measured ([`ColourNeed`]), and where the game keeps its colour mode
//!   when that is known.
//! - **A setting is data** ([`Setting`]): the file it lives in ([`SettingFile`]) and how its value
//!   stands in the file's text ([`SettingRead`]). The game brings only that; it opens
//!   no file (crate doc, Machinery stays out). The settings page reads the files (`ui-settings`,
//!   `game_settings`); two settings in one file are read from one read of it.
//! - **Reading is no touch of the game** (rule `anticheat`): a plain settings file of the game or
//!   of the Steam client, read with shared access and never written, no process handle.

use bsp_model::kept::{self, Str};
use serde::{Deserialize, Serialize};

use crate::language::{ini_value, steam_manifest_language};

/// What a HUD game's screen rules need of its settings (module doc).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct HudNeeds {
    /// Where the game keeps its language, as a language tag (`crate::language`); `None` where
    /// that is not known.
    #[serde(default)]
    pub language: Option<Setting>,
    pub colours: ColourNeed,
}

/// Whether a profile needs the game's default colours (module doc, The colours).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColourNeed {
    /// It reads no hue: every colour mode of the game works.
    Any,
    /// Only the game's default colours; the setting of its colour mode, where it is known.
    DefaultOnly(Option<Setting>),
    /// The default colours and the colour-blind modes listed by the names the game gives them;
    /// the setting of its colour mode, where it is known.
    Listed(#[serde(deserialize_with = "kept::texts")] &'static [Str], Option<Setting>),
}

impl ColourNeed {
    /// Whether the game set to `mode` gives the colours the profile reads.
    pub fn allows(&self, mode: &ColourMode) -> bool {
        match (self, mode) {
            (Self::Any, _) | (_, ColourMode::Default) => true,
            (Self::DefaultOnly(_), ColourMode::ColourBlind(_)) => false,
            (Self::Listed(modes, _), ColourMode::ColourBlind(name)) => {
                modes.iter().any(|listed| listed.eq_ignore_ascii_case(name))
            }
        }
    }

    /// The setting of the game's colour mode, where the profile cares and it is known.
    pub const fn setting(&self) -> Option<Setting> {
        match self {
            Self::Any => None,
            Self::DefaultOnly(setting) | Self::Listed(_, setting) => *setting,
        }
    }
}

/// The colour mode a game is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColourMode {
    Default,
    /// A colour-blind mode, by the name the game gives it ("Tritanopia").
    ColourBlind(String),
}

impl ColourMode {
    /// The mode a game's settings name by `value`.
    pub fn named(value: String) -> Self {
        if value.is_empty() || value.eq_ignore_ascii_case("default") {
            Self::Default
        } else {
            Self::ColourBlind(value)
        }
    }
}

/// One setting of a game: the file it lives in and how its value stands in the file's text
/// (module doc).
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Setting {
    pub file: SettingFile,
    pub read: SettingRead,
}

impl Setting {
    /// The value the file's text names; `None` when it names none.
    pub fn value(&self, text: &str) -> Option<String> {
        let value = match self.read {
            SettingRead::Ini { section, key } => ini_value(text, section, key),
            SettingRead::SteamLanguage => steam_manifest_language(text),
        };
        value.map(str::to_owned)
    }
}

/// How a setting's value stands in its file's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingRead {
    /// `key=value` below `[section]`.
    Ini {
        #[serde(deserialize_with = "kept::text")]
        section: Str,
        #[serde(deserialize_with = "kept::text")]
        key: Str,
    },
    /// Steam's language of the game in its app manifest, as a language tag.
    SteamLanguage,
}

/// The file a game's setting lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingFile {
    /// A file below the user's `AppData\Local`, one name per entry.
    #[serde(deserialize_with = "kept::texts")]
    LocalAppData(&'static [Str]),
    /// The game's Steam app manifest, `steamapps\appmanifest_<id>.acf` of the Steam library that
    /// holds the game (`Game::steam_app_id`): Steam's settings of the game, its language.
    SteamManifest,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_need_allows_the_modes_it_reads() {
        let blind = |name: &str| ColourMode::ColourBlind(name.to_owned());
        let default_only = ColourNeed::DefaultOnly(None);
        let listed = ColourNeed::Listed(&["Deuteranopia"], None);
        assert!(ColourNeed::Any.allows(&blind("Tritanopia")));
        assert!(
            default_only.allows(&ColourMode::Default) && !default_only.allows(&blind("Tritanopia"))
        );
        assert!(listed.allows(&blind("deuteranopia")) && !listed.allows(&blind("Protanopia")));
    }
}
