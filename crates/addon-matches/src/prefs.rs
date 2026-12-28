//! What the user chose in the add-on's page, one JSON file in the add-on's folder. Every switch
//! starts off: each one writes into the user's clips, the disk or a game's folder, or asks
//! a service.

use std::path::Path;
use std::{fs, io};

use bsp_store::atomic::write_json;
use serde::{Deserialize, Serialize};

use crate::play::Options;
use crate::{cs2, deadlock};

const FILE: &str = "switches.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch of the page each")]
pub struct Prefs {
    /// Read the score of Counter-Strike 2 ([`crate::cs2`]).
    pub cs2: bool,
    /// Follow Deadlock's matches, which asks a public service about each ([`crate::deadlock`]).
    pub deadlock: bool,
    /// Tag the clips of a match ([`crate::tagging`]).
    pub tags: bool,
    /// Make the highlights video when a match ends.
    pub highlights: bool,
    /// Make the play of the game when a match ends ([`crate::play`]).
    pub play: bool,
    /// Record whole matches ([`crate::whole`]).
    pub whole: bool,
    /// How a play of the game is made.
    pub options: Options,
    /// Each game has options of its own ([`Prefs::of`]).
    pub per_game: bool,
    pub games: OfGames,
}

/// The options of the games whose own the user changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OfGames {
    pub league: Option<Options>,
    pub cs2: Option<Options>,
    pub deadlock: Option<Options>,
}

impl OfGames {
    fn of(&mut self, game: &str) -> Option<&mut Option<Options>> {
        match game {
            _ if game == game_league::GAME.id => Some(&mut self.league),
            _ if game == cs2::GAME.id => Some(&mut self.cs2),
            _ if game == deadlock::GAME.id => Some(&mut self.deadlock),
            _ => None,
        }
    }
}

impl Prefs {
    /// How a play of `game` is made: as every game's, unless it has options of its own.
    pub fn of(mut self, game: &str) -> Options {
        *self.of_mut(Some(game))
    }

    /// The options a change of `game`'s goes to, or of every game's.
    pub fn of_mut(&mut self, game: Option<&str>) -> &mut Options {
        let own = game.filter(|_| self.per_game).and_then(|game| self.games.of(game));
        match own {
            Some(own) => own.get_or_insert(self.options),
            None => &mut self.options,
        }
    }
}

/// The switches kept in `folder`; those of a file that does not read are off.
pub fn read(folder: &Path) -> Prefs {
    let Ok(text) = fs::read(folder.join(FILE)) else { return Prefs::default() };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        tracing::warn!("The add-on's settings do not read: {error}");
        Prefs::default()
    })
}

pub fn write(folder: &Path, prefs: Prefs) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    write_json(&folder.join(FILE), &prefs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_has_options_of_its_own_once_the_user_changes_them() {
        let league = game_league::GAME.id;
        let shared = Options { before: 5_000, ..Options::default() };
        let mut prefs = Prefs { options: shared, per_game: true, ..Prefs::default() };
        prefs.of_mut(Some(league)).system = false;
        let own = Options { system: false, ..shared };
        assert_eq!((prefs.of(league), prefs.of(cs2::GAME.id)), (own, shared));
        // The others follow what is chosen for all; no game the add-on knows is every game's.
        prefs.options.after = 8_000;
        assert_eq!((prefs.of(league).after, prefs.of(deadlock::GAME.id).after), (4_000, 8_000));
        assert_eq!(prefs.of("minecraft"), prefs.options);
        // Switched off it holds nowhere, and is kept for the next time.
        prefs.per_game = false;
        assert_eq!(prefs.of(league), prefs.options);
        prefs.per_game = true;
        assert_eq!(prefs.of(league), own);
    }

    #[test]
    fn the_switches_are_kept_and_start_off() {
        let folder = std::env::temp_dir().join(format!("bsp-prefs-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        assert_eq!(read(&folder), Prefs::default());
        let options = Options { name: false, before: 8_000, ..Options::default() };
        let prefs = Prefs { tags: true, options, ..Prefs::default() };
        write(&folder, prefs).unwrap();
        assert_eq!(read(&folder), prefs);
        // A file from before the play had options, and one with a part of them.
        fs::write(folder.join(FILE), r#"{"play":true}"#).unwrap();
        assert_eq!(read(&folder), Prefs { play: true, ..Prefs::default() });
        fs::write(folder.join(FILE), r#"{"options":{"system":false}}"#).unwrap();
        let options = Options { system: false, ..Options::default() };
        assert_eq!(read(&folder), Prefs { options, ..Prefs::default() });
        fs::write(folder.join(FILE), "{").unwrap();
        assert_eq!(read(&folder), Prefs::default());
        fs::remove_dir_all(folder).unwrap();
    }
}
