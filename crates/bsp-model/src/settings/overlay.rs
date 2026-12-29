//! How the input overlay looked that the app drew itself, for every game and per game: read, and
//! written back as it was, for what still needs it. The add-ons that draw the overlay now start with
//! its look (`crate::clip::overlay::of_addon`), and the video of a link has it in its picture.
//!
//! - **Three homes, the nearest wins.** Each home is a whole overlay (the switch, the places,
//!   the sizes, the looks, the shown keys): a clip's own (its sidecar's), else its game's
//!   ([`OverlaySettings::games`]), else the one for all games ([`OverlaySettings::defaults`]);
//!   [`OverlaySettings::of_clip`]. Whether it shows says [`super::LayerSettings`].
//! - **In the file.** The section `overlay`: `{"defaults": {...}, "games": {"cs2": {...}}}`. A
//!   file without it has the defaults and no game; a section in a shape this build cannot read
//!   (a newer version's, or the first version's look values, which were replaced) loads as
//!   the default instead of failing the file (rule `desktop`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::clip::{InputOverlay, Sidecar};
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
    /// The overlay of the clips of `game` that have none of their own.
    pub fn for_game(&self, game: &GameId) -> &InputOverlay {
        self.games.get(game).unwrap_or(&self.defaults)
    }

    /// Whether `game` has an overlay of its own ("Own look for this game").
    pub fn game_has_own(&self, game: &GameId) -> bool {
        self.games.contains_key(game)
    }

    /// The overlay `sidecar`'s clip is shown with (module doc, Whose value).
    pub fn of_clip<'a>(&'a self, sidecar: &'a Sidecar) -> &'a InputOverlay {
        sidecar.overlay.as_ref().unwrap_or_else(|| self.for_game(&sidecar.game))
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
    use crate::clip::overlay::{CapPreset, KeysPreset, KeysStyle, MousePreset, MouseStyle};
    use crate::settings::Settings;

    #[test]
    fn a_clip_follows_its_own_overlay_then_its_games_then_the_all_games_default() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let mut overlay = OverlaySettings::default();
        let on = InputOverlay { on: true, ..InputOverlay::default() };
        overlay.set_for_game(&cs2, on.clone());
        assert!(overlay.for_game(&cs2).on && !overlay.for_game(&finals).on);

        let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        let path = std::path::Path::new(&dir).join("tests").join("fixtures");
        let read = |name: &str| -> Sidecar {
            serde_json::from_str(&std::fs::read_to_string(path.join(name)).unwrap()).unwrap()
        };
        let (old, own) = (read("sidecar_v1.json"), read("sidecar_v4_depth.json"));
        assert_eq!(overlay.of_clip(&old), &on, "a cs2 clip without its own follows the game's");
        assert_eq!(overlay.of_clip(&own), own.overlay.as_ref().unwrap(), "its own wins");
    }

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
