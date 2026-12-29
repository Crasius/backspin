//! The switches of the layers over the clips that have none of their own ([`Layers`]): one for all
//! games, and one for each game the user chose otherwise for.
//!
//! The first start after an update reads them from the input overlay's old section
//! ([`LayerSettings::from`], `Settings::normalized`); after that the old section says nothing here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::OverlaySettings;
use crate::clip::Sidecar;
use crate::clip::layers::Layers;
use crate::game::GameId;

/// The layers' switches for all games and per game (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayerSettings {
    /// `None` in a file from before the switches, until the old section was read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<Layers>,
    /// The games with switches of their own.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub games: BTreeMap<GameId, Layers>,
}

impl LayerSettings {
    /// The switches a clip of `game` shows while its own are `own`.
    pub fn shown(&self, own: Option<&Layers>, game: &GameId) -> Layers {
        own.or_else(|| self.games.get(game)).or(self.all.as_ref()).cloned().unwrap_or_default()
    }

    /// The switches of the clip of `sidecar`.
    pub fn of_clip(&self, sidecar: &Sidecar) -> Layers {
        self.shown(sidecar.own_layers().as_ref(), &sidecar.game)
    }
}

impl LayerSettings {
    /// What a new user starts with: no layer stands over a clip.
    pub(super) fn at_first() -> Self {
        Self { all: Some(Layers::default()), games: BTreeMap::new() }
    }
}

impl From<&OverlaySettings> for LayerSettings {
    fn from(old: &OverlaySettings) -> Self {
        let games = old.games.iter().map(|(game, own)| (game.clone(), Layers::from(own)));
        Self { all: Some(Layers::from(&old.defaults)), games: games.collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::InputOverlay;
    use crate::settings::Settings;

    #[test]
    fn a_clip_has_its_own_switches_then_its_games_then_those_for_all() {
        let cs2 = GameId::new("cs2");
        let mut settings = LayerSettings::default();
        assert_eq!(settings.shown(None, &cs2), Layers::default(), "off at first");
        let on = Layers { on: true, ..Layers::default() };
        settings.games.insert(cs2.clone(), on.clone());
        assert_eq!(settings.shown(None, &cs2), on);
        assert_eq!(settings.shown(Some(&Layers::default()), &cs2), Layers::default());
    }

    #[test]
    fn the_first_start_takes_the_old_overlays_switches_and_a_later_one_does_not() {
        let cs2 = GameId::new("cs2");
        let mut old = Settings::default();
        let mut own = InputOverlay { on: true, ..InputOverlay::default() };
        own.keys.on = false;
        old.overlay.set_for_game(&cs2, own);
        old.layers = LayerSettings::default();
        let mut new = old.normalized();
        let layers = new.layers.shown(None, &cs2);
        assert!(layers.shows("mouse-overlay", "pad") && !layers.shows("keyboard-overlay", "keys"));
        assert!(!new.layers.shown(None, &GameId::new("the-finals")).on);

        new.layers.games.clear();
        let file = serde_json::to_string(&new).unwrap();
        let again = serde_json::from_str::<Settings>(&file).unwrap().normalized();
        assert_eq!(again.layers, new.layers, "what the user took away stays away");
        assert!(again.overlay.game_has_own(&cs2), "and the old section is still in the file");
    }
}
