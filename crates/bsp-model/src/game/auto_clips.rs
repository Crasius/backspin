//! The one "Auto clips" switch of a supported game (fixed integrations). The user never
//! assembles a game's sources; a game the catalog gives sources gets one switch, and the switch
//! maps onto the settings the recorder already follows:
//!
//! - **On** ([`enable_auto_clips`]): a game with a push source is in `integrations.installed`,
//!   so the recorder writes its config file into the game's folder, and the game is not in
//!   `auto_clips.disabled_games`, so its poll sources and screen rules run and the trigger policy
//!   takes its events.
//! - **Off** ([`disable_auto_clips`]): the game leaves `installed`, so the recorder removes its
//!   file, and the game joins `disabled_games`, which stops every other source of it (the
//!   recorder opens no poll connection for it).
//! - **State** ([`auto_clips_on`]): on when the game has a source, its push source (if any) is
//!   installed and it is not switched off. A poll source has no file to install, so a poll game
//!   is on until the user switches it off, like a screen-rules game. A game without sources is
//!   never on; enabling it changes nothing it could use.
//!
//! These change the settings only; the app saves them and the recorder applies them
//! (`bsp-engine` module `gsi` for the files), as for every other setting.

use super::{GameProfile, GameSource};
use crate::settings::Settings;

/// Whether `game` makes auto clips with `settings` (module doc, State).
pub fn auto_clips_on(game: &GameProfile, settings: &Settings) -> bool {
    let installed = &settings.integrations.installed;
    !game.sources.is_empty()
        && !settings.auto_clips.disabled_games.contains(&game.id)
        && (!game.has_source(GameSource::LocalApiPush) || installed.contains(&game.id))
}

/// Switches auto clips of `game` on (module doc, On).
pub fn enable_auto_clips(game: &GameProfile, settings: &mut Settings) {
    if game.has_source(GameSource::LocalApiPush) {
        settings.integrations.installed.insert(game.id.clone());
    }
    settings.auto_clips.disabled_games.retain(|id| *id != game.id);
}

/// Switches auto clips of `game` off (module doc, Off).
pub fn disable_auto_clips(game: &GameProfile, settings: &mut Settings) {
    settings.integrations.installed.remove(&game.id);
    if !settings.auto_clips.disabled_games.contains(&game.id) {
        settings.auto_clips.disabled_games.push(game.id.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::game::GameId;

    fn game(id: &str, sources: &[GameSource]) -> GameProfile {
        GameProfile {
            id: GameId::new(id),
            name: id.to_owned(),
            executables: Vec::new(),
            sources: sources.to_vec(),
        }
    }

    #[test]
    fn a_push_game_switches_its_integration_and_its_entry_in_the_disabled_list() {
        let dota = game("dota-2", &[GameSource::LocalApiPush]);
        let mut settings = Settings::default();
        assert!(!auto_clips_on(&dota, &settings), "not installed by default");
        enable_auto_clips(&dota, &mut settings);
        assert_eq!(settings.integrations.installed, BTreeSet::from([dota.id.clone()]));
        assert!(auto_clips_on(&dota, &settings));
        disable_auto_clips(&dota, &mut settings);
        disable_auto_clips(&dota, &mut settings);
        assert!(settings.integrations.installed.is_empty(), "the recorder removes the file");
        assert_eq!(
            settings.auto_clips.disabled_games,
            std::slice::from_ref(&dota.id),
            "listed once"
        );
        assert!(!auto_clips_on(&dota, &settings));
        enable_auto_clips(&dota, &mut settings);
        assert!(auto_clips_on(&dota, &settings));
        assert_eq!(settings.auto_clips.disabled_games, []);
    }

    #[test]
    fn a_screen_rules_game_switches_only_its_entry_and_a_game_without_sources_stays_off() {
        let finals = game("the-finals", &[GameSource::ScreenRules]);
        let mut settings = Settings::default();
        assert!(auto_clips_on(&finals, &settings), "on by default");
        disable_auto_clips(&finals, &mut settings);
        assert!(!auto_clips_on(&finals, &settings));
        assert!(settings.integrations.installed.is_empty());
        enable_auto_clips(&finals, &mut settings);
        assert!(auto_clips_on(&finals, &settings));

        let valorant = game("valorant", &[]);
        enable_auto_clips(&valorant, &mut settings);
        assert!(!auto_clips_on(&valorant, &settings), "no source, so no auto clips");
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn a_poll_game_is_on_until_switched_off_and_installs_nothing() {
        let league = game("league-of-legends", &[GameSource::LocalApiPoll]);
        let mut settings = Settings::default();
        assert!(auto_clips_on(&league, &settings), "nothing to install, on by default");
        disable_auto_clips(&league, &mut settings);
        assert!(!auto_clips_on(&league, &settings));
        assert!(settings.integrations.installed.is_empty());
        assert_eq!(settings.auto_clips.disabled_games, std::slice::from_ref(&league.id));
        enable_auto_clips(&league, &mut settings);
        assert!(auto_clips_on(&league, &settings));
        assert_eq!(settings, Settings::default());
    }
}
