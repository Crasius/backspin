//! The input overlay's defaults: how the overlay of a clip without its own
//! looks, for every game and per game.
//!
//! - **Two things, two homes.** Whether input is recorded, which keys and whether their press
//!   depth, are recording values (`RecordingSettings::input`, `input_keys` and `input_depth`):
//!   the recorder takes the switch and the keys at once and the depth when a session starts. How the layer looks on a clip is here, and
//!   only the app reads it.
//! - **Three homes, the nearest wins.** Each home is a whole overlay (the switch, the places,
//!   the sizes, the looks, the shown keys): a clip's own (its sidecar's), else its game's
//!   ([`OverlaySettings::games`]), else the one for all games ([`OverlaySettings::defaults`]);
//!   [`OverlaySettings::of_clip`]. The popover's "Applies to" writes one of them.
//! - **A home of its own stays until it is reset.** A game has a look of its own from the moment
//!   the user makes one ([`OverlaySettings::set_for_game`]) until they reset it
//!   ([`OverlaySettings::reset_game`]), also while it equals the default, as a game's own
//!   recording value does (`per_game`). So a change to the default
//!   ([`OverlaySettings::set_for_all`]) reaches every game and clip without one of its own and
//!   no other.
//! - **Off by default.** The all-games default has the layer off with both parts ready, the pad
//!   as Plate and the keyboard as Fill with the keys of Left hand (the user's picks): nothing
//!   shows on a clip until the user turns it on for that clip or for a game.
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

    /// Makes `overlay` the own overlay of `game`; it stays, also while it equals the default,
    /// until [`OverlaySettings::reset_game`].
    pub fn set_for_game(&mut self, game: &GameId, overlay: InputOverlay) {
        self.games.insert(game.clone(), overlay.normalized());
    }

    /// `game` follows the default again ("Reset to the default").
    pub fn reset_game(&mut self, game: &GameId) {
        self.games.remove(game);
    }

    /// Makes `overlay` the default for all games. The games with an overlay of their own keep
    /// it.
    pub fn set_for_all(&mut self, overlay: InputOverlay) {
        self.defaults = overlay.normalized();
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
    use crate::clip::overlay::{CapPreset, KeySet, KeysPreset, KeysStyle, MousePreset, MouseStyle};
    use crate::settings::Settings;

    /// Input is recorded by default, mouse, keys and their press depth, with the
    /// capture set of 26 left-hand keys; the layer itself is off until the user turns it on,
    /// and then shows the user's picks.
    #[test]
    fn the_defaults_record_input_and_keep_the_layer_off() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.recording.input, "recorded by default");
        assert!(settings.recording.input_depth, "the press depth too");
        assert_eq!(settings.recording.input_keys, KeySet::LEFT_HAND);
        assert_eq!(settings.recording.input_keys.len(), 26);
        let overlay = &settings.overlay.defaults;
        assert!(!overlay.on && overlay.mouse.on && overlay.keys.on);
        assert_eq!(overlay.mouse.style, MouseStyle::Preset(MousePreset::Plate));
        assert_eq!(overlay.keys.style, KeysStyle::Preset(KeysPreset::Fill));
        assert_eq!(overlay.keys.preset, CapPreset::LeftHand);
        let json = serde_json::to_string(&settings).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
        let off: Settings = serde_json::from_str(
            r#"{"recording":{"input":false,"input_keys":[17,57],"input_depth":false}}"#,
        )
        .unwrap();
        assert!(!off.recording.input && !off.recording.input_depth);
        assert_eq!(off.recording.input_keys.len(), 2, "W and Space");
    }

    /// The settings of the first builds: the default's and a game's named layout load
    /// as presets, a game's own caps with their cells as Custom with their keys and labels.
    #[test]
    fn the_overlay_settings_of_the_first_builds_load_with_presets_and_custom_caps() {
        let json = r#"{"overlay":{
            "defaults":{"keys":{"layout":"compact"}},
            "games":{"cs2":{"keys":{"layout":"left_hand","caps":[
                {"key":{"key":15},"cell":{"x":0,"y":24,"w":4,"h":4},"label":"Score"}
            ]}}}
        }}"#;
        let settings: Settings = serde_json::from_str(json).unwrap();
        let overlay = settings.overlay;
        assert_eq!(overlay.defaults.keys.preset, CapPreset::Movement, "Compact as Movement");
        let cs2 = &overlay.for_game(&GameId::new("cs2")).keys;
        assert_eq!(cs2.preset, CapPreset::LeftHand);
        let caps = cs2.caps.as_ref().expect("the game's own caps");
        assert_eq!((caps.len(), caps[0].label.as_deref()), (1, Some("Score")));
    }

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

    /// Scopes: a game's own overlay stays until it is reset, also while it equals the
    /// default, and a change to the default leaves it alone.
    #[test]
    fn a_games_own_overlay_stays_until_it_is_reset_and_the_default_reaches_only_the_others() {
        let (cs2, finals) = (GameId::new("cs2"), GameId::new("the-finals"));
        let mut overlay = OverlaySettings::default();
        overlay.set_for_game(&cs2, InputOverlay::default());
        assert!(overlay.game_has_own(&cs2), "equal to the default, and still its own");
        assert!(!overlay.game_has_own(&finals));

        let mut wide = InputOverlay { on: true, ..InputOverlay::default() };
        wide.keys.preset = CapPreset::Minimal;
        overlay.set_for_all(wide.clone());
        assert_eq!(overlay.for_game(&finals), &wide, "a game without its own follows");
        assert_eq!(overlay.for_game(&cs2), &InputOverlay::default(), "cs2 keeps its own");

        let settings = Settings { overlay, ..Settings::default() }.normalized();
        assert!(settings.overlay.game_has_own(&cs2), "normalizing keeps the entry");
        let json = serde_json::to_string(&settings).unwrap();
        let mut overlay = serde_json::from_str::<Settings>(&json).unwrap().overlay;
        assert!(overlay.game_has_own(&cs2), "and so does the file");

        overlay.reset_game(&cs2);
        assert_eq!((overlay.for_game(&cs2), overlay.games.len()), (&wide, 0), "back one step");
    }

    #[test]
    fn a_section_this_build_cannot_read_loads_as_the_default_and_keeps_the_rest_of_the_file() {
        let file = r#"{"overlay":["a newer shape"],"recording":{"frame_rate":240}}"#;
        let settings: Settings = serde_json::from_str(file).unwrap();
        assert_eq!(settings.overlay, OverlaySettings::default());
        assert_eq!(settings.recording.frame_rate, 240);
        let file = r#"{"overlay":{"games":{"cs2":{"on":true},"x":{}}}}"#;
        let settings = serde_json::from_str::<Settings>(file).unwrap().normalized();
        let games: Vec<&str> = settings.overlay.games.keys().map(GameId::as_str).collect();
        assert_eq!(games, ["cs2", "x"], "x equals the default and is still x's own");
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
