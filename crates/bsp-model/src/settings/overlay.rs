//! How the input overlay looked that the app drew itself, for every game and per game: read, and
//! written back as it was, for what still needs it. The add-ons that draw the overlay now start with
//! its look (`crate::clip::overlay::of_addon`).
//!
//! - **Whose.** Each is a whole overlay (the switch, the places, the sizes, the looks, the shown
//!   keys): a game's own ([`OverlaySettings::games`]), else the one for all games
//!   ([`OverlaySettings::defaults`]). A clip's own is in its sidecar.
//! - **In the file.** The section `overlay`: `{"defaults": {...}, "games": {"cs2": {...}}}`. A
//!   file without it has the defaults and no game; a section in a shape this build cannot read
//!   (a newer version's, or the first version's look values, which were replaced) loads as
//!   the default instead of failing the file (rule `desktop`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clip::InputOverlay;
use crate::game::GameId;

/// The overlay defaults (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    /// The overlay of every clip whose game has none of its own.
    pub defaults: InputOverlay,
    /// The games with an overlay of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<GameId, InputOverlay>,
}

impl OverlaySettings {
    /// Whether `game` has an overlay of its own ("Own look for this game").
    pub fn game_has_own(&self, game: &GameId) -> bool {
        self.games.contains_key(game)
    }

    /// Makes `overlay` the own overlay of `game`; it stays, also while it equals the default.
    pub fn set_for_game(&mut self, game: &GameId, overlay: InputOverlay) {
        self.games.insert(game.clone(), overlay.normalized());
    }

    /// The overlays with every place and cap in its bounds.
    #[must_use]
    pub(super) fn normalized(mut self) -> Self {
        self.defaults = self.defaults.normalized();
        let games = std::mem::take(&mut self.games);
        self.games =
            games.into_iter().map(|(game, overlay)| (game, overlay.normalized())).collect();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::overlay::{KeysPreset, KeysStyle, MousePreset, MouseStyle};
    use crate::settings::Settings;

    #[test]
    fn a_section_this_build_cannot_read_loads_as_the_default_and_keeps_the_rest_of_the_file() {
        let file = r#"{"overlay":["a newer shape"],"recording":{"frame_rate":240}}"#;
        let settings: Settings = serde_json::from_str(file).unwrap();
        assert_eq!(settings.overlay, OverlaySettings::default());
        assert_eq!(settings.recording.frame_rate, 240);
    }

    /// The settings a build of the first version wrote (Ink and Movement as the
    /// defaults, a game on Drift with the Sink effect): the replaced look values load as
    /// the new defaults, and the rest of the file stays.
    #[test]
    fn settings_with_the_first_versions_look_values_load_as_the_new_defaults() {
        let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        let path = std::path::Path::new(&dir).join("tests/fixtures/settings_overlay_v1.json");
        let file = std::fs::read_to_string(path).unwrap();
        assert!(
            file.contains("\"drift\"") && file.contains("\"sink\"") && file.contains("\"ink\"")
        );
        let settings = serde_json::from_str::<Settings>(&file).unwrap().normalized();
        assert_eq!(settings.overlay, OverlaySettings::default());
        assert_eq!(settings.overlay.defaults.mouse.style, MouseStyle::Preset(MousePreset::Plate));
        assert_eq!(settings.overlay.defaults.keys.style, KeysStyle::Preset(KeysPreset::Fill));
        assert_eq!(settings.recording.frame_rate, 240, "the rest of the file loads");
        assert!(!settings.recording.input && settings.recording.input_depth);
    }
}
