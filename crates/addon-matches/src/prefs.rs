//! What the user chose in the add-on's page, one JSON file in the add-on's folder. What writes into
//! the user's clips, the disk or a game's folder, or asks a service starts off; what only shows,
//! and the finer choices behind a switch, start as the add-on worked before they could be chosen.

use std::path::Path;
use std::{fs, io};

use bsp_store::atomic::write_json;
use serde::{Deserialize, Serialize};

use crate::montage::Cut;
use crate::play::Options;
use crate::{cs2, deadlock};

const FILE: &str = "switches.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch of the page each")]
pub struct Prefs {
    /// Read the matches of League of Legends ([`crate::league`]).
    pub league: bool,
    /// Read the score of Counter-Strike 2 ([`crate::cs2`]).
    pub cs2: bool,
    /// Follow Deadlock's matches, which asks a public service about each ([`crate::deadlock`]).
    pub deadlock: bool,
    /// Tag the clips of a match ([`crate::tagging`]).
    pub tags: bool,
    /// Which tags those are.
    pub tag: Picked,
    /// Make the highlights video when a match ends.
    pub highlights: bool,
    /// The fewest kills of a match that gets one by itself.
    pub fewest: u32,
    /// How a highlights video is cut, also one made from a clip's menu.
    pub cut: Cut,
    /// Make the play of the game when a match ends ([`crate::play`]).
    pub play: bool,
    /// Record whole matches ([`crate::whole`]).
    pub whole: bool,
    /// Of these games.
    pub whole_league: bool,
    pub whole_cs2: bool,
    /// What the library shows of a match.
    pub library: Library,
    /// What a clip's menu offers.
    pub menu: Menu,
    /// How a clip is sent to the user's channel ([`crate::discord`]).
    pub discord: Sending,
    /// How a play of the game is made.
    pub options: Options,
    /// Each game has options of its own ([`Prefs::of`]).
    pub per_game: bool,
    pub games: OfGames,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            league: true,
            cs2: false,
            deadlock: false,
            tags: false,
            tag: Picked::default(),
            highlights: false,
            fewest: 1,
            cut: Cut::default(),
            play: false,
            whole: false,
            whole_league: true,
            whole_cs2: true,
            library: Library::default(),
            menu: Menu::default(),
            discord: Sending::default(),
            options: Options::default(),
            per_game: false,
            games: OfGames::default(),
        }
    }
}

/// The kinds of tags a clip gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch of the page each")]
pub struct Picked {
    /// The champion, the hero or the map.
    pub who: bool,
    pub mode: bool,
    pub result: bool,
    /// The best run of kills.
    pub run: bool,
}

impl Default for Picked {
    fn default() -> Self {
        Self { who: true, mode: true, result: true, run: true }
    }
}

/// What the library shows of a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch of the page each")]
pub struct Library {
    /// The match under each clip, with the champion's picture.
    pub line: bool,
    /// The clips of a match together under its heading.
    pub group: bool,
    /// The items and augments in the heading.
    pub items: bool,
    /// The damage in the heading.
    pub damage: bool,
    /// Whom each kill hit.
    pub kills: bool,
}

impl Default for Library {
    fn default() -> Self {
        Self { line: true, group: true, items: true, damage: true, kills: true }
    }
}

/// The entries of a clip's menu. The way to Discord is there once a channel is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "one switch of the page each")]
pub struct Menu {
    pub copy: bool,
    pub highlights: bool,
    pub play: bool,
    pub day: bool,
    pub clean: bool,
    pub phone: bool,
}

impl Default for Menu {
    fn default() -> Self {
        Self { copy: true, highlights: true, play: true, day: true, clean: true, phone: true }
    }
}

/// How a clip is sent to Discord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sending {
    /// The match's words go with it.
    pub words: bool,
    /// The largest file the server takes, in MiB.
    pub largest: u32,
}

impl Default for Sending {
    fn default() -> Self {
        Self { words: true, largest: 10 }
    }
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
    /// Whether a whole match is to be recorded while one of League of Legends or of
    /// Counter-Strike 2 runs, as said.
    pub fn records(&self, league: bool, cs2: bool) -> bool {
        self.whole && ((self.whole_league && league) || (self.whole_cs2 && cs2))
    }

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

    #[test]
    fn a_file_from_before_the_choices_works_as_it_did() {
        let kept: Prefs = serde_json::from_str(r#"{"tags":true,"whole":true}"#).unwrap();
        assert_eq!(kept, Prefs { tags: true, whole: true, ..Prefs::default() });
        assert!(kept.league && kept.library.group && kept.menu.phone && kept.tag.who);
        assert_eq!((kept.cut, kept.discord.largest), (Cut::default(), 10));
    }

    #[test]
    fn only_the_games_picked_are_recorded_whole() {
        let prefs = Prefs { whole: true, whole_cs2: false, ..Prefs::default() };
        assert!(prefs.records(true, false));
        assert!(!prefs.records(false, true), "that game is off");
        assert!(!prefs.records(false, false), "no match runs");
        assert!(!Prefs { whole: false, ..prefs }.records(true, true));
    }
}
