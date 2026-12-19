//! `games.json` in the config folder: the games without a profile that the recorder found or the
//! user added by their program file, each with its Record switch, its check and its strikes
//! (`bsp_model::game` module `detected`). The recorder is the file's only writer,
//! so a switch the user flips in the app travels to the recorder over `bsp-ipc` and comes back
//! here through it; the app only reads the file.
//!
//! - **Load** ([`load`]): the damaged-file policy of [`crate::json_file`]. A missing file is an
//!   empty list; a damaged one moves aside and gives an empty list plus a note for the log, so
//!   the recorder records every game again until the user turns one off.
//! - **Read** ([`read`]): the app's view of the file, which never moves or writes it.
//! - **Save** ([`save`]): atomic and pretty, only when the list changed (the engine reports a
//!   game once per session, never per scan).
//! - **Format**: `{"version": 2, "games": [...]}`. Missing fields take their defaults (a game
//!   without `record` records, one without `judged` runs the whole rule at its next start, one
//!   without `misses` has no strike), unknown ones are ignored, so a newer file still loads.
//! - **Version 1**, also a file without a version. Its `found: "full_screen"` reads as
//!   `evidence`. Every entry that is not a store's counts as judged: the start check
//!   of the ones found by full screen counts as passed, and an added game is never checked. A
//!   store entry stays unjudged and runs the whole rule once at its next start in front. The
//!   next save writes version 2.

use std::io;

use bsp_model::game::{DetectedGame, Discovery};
use serde::{Deserialize, Serialize};

use crate::AppPaths;
use crate::json_file::{self, LoadNote};

/// The format version this build writes.
pub const GAMES_FILE_VERSION: u32 = 2;

/// The file as it is read (module doc, Version 1).
#[derive(Deserialize)]
#[serde(default)]
struct Stored {
    version: u32,
    games: Vec<DetectedGame>,
}

impl Default for Stored {
    fn default() -> Self {
        Self { version: 1, games: Vec::new() }
    }
}

impl Stored {
    /// The games as this build holds them (module doc, Version 1).
    fn games(self) -> Vec<DetectedGame> {
        let mut games = self.games;
        if self.version < 2 {
            let unchecked = games.iter_mut().filter(|g| !matches!(g.found, Discovery::Store(_)));
            for game in unchecked {
                game.judged = true;
            }
        }
        games
    }
}

/// The file as it is written.
#[derive(Serialize)]
struct Saved<'a> {
    version: u32,
    games: &'a [DetectedGame],
}

/// The remembered games and why the list is empty when the file was not usable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GamesLoad {
    pub games: Vec<DetectedGame>,
    pub note: Option<LoadNote>,
}

/// Loads the remembered games; never fails (module doc, Load).
pub fn load(paths: &AppPaths) -> GamesLoad {
    let loaded = json_file::load_json::<Stored>(&paths.detected_games_file());
    GamesLoad { games: loaded.value.games(), note: loaded.note }
}

/// The remembered games for a reader that is not the recorder (the app's settings page): it
/// never moves or writes the file, so the recorder stays its only writer. A missing, unreadable
/// or damaged file reads as no games; the recorder sets a damaged one aside when it loads it.
pub fn read(paths: &AppPaths) -> Vec<DetectedGame> {
    let bytes = std::fs::read(paths.detected_games_file()).unwrap_or_default();
    serde_json::from_slice::<Stored>(&bytes).map(Stored::games).unwrap_or_default()
}

/// Saves `games` atomically (module doc, Save).
pub fn save(paths: &AppPaths, games: &[DetectedGame]) -> io::Result<()> {
    let saved = Saved { version: GAMES_FILE_VERSION, games };
    json_file::save_json(&paths.detected_games_file(), &saved)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bsp_model::game::{Discovery, GameId, GameStore};
    use bsp_model::time::WallTime;

    use super::*;
    use crate::atomic;
    use crate::scratch::Scratch;

    fn game(id: &str, found: Discovery, record: bool) -> DetectedGame {
        DetectedGame {
            id: GameId::new(id),
            name: id.to_owned(),
            found,
            executables: vec![format!("{id}.exe")],
            first_seen: WallTime::from_unix_millis(1_000),
            last_seen: WallTime::from_unix_millis(2_000),
            record,
            judged: true,
            misses: 0,
        }
    }

    #[test]
    fn a_missing_file_is_an_empty_list_and_a_saved_list_reads_back() {
        let scratch = Scratch::new("games-round-trip");
        let paths = scratch.paths();
        assert_eq!(load(&paths), GamesLoad::default());
        let unjudged = DetectedGame {
            judged: false,
            misses: 2,
            ..game("FPSAimTrainer", Discovery::Store(GameStore::Steam), true)
        };
        let games = [
            unjudged,
            game("Celeste", Discovery::Evidence, false),
            game("Hollow-Knight", Discovery::Added, true),
        ];
        save(&paths, &games).unwrap();
        assert_eq!(paths.detected_games_file(), paths.config_dir().join("games.json"));
        assert_eq!(load(&paths), GamesLoad { games: games.to_vec(), note: None });
        assert_eq!(read(&paths), games);
        let text = fs::read_to_string(paths.detected_games_file()).unwrap();
        assert!(text.contains(r#""version": 2"#), "{text}");
        assert!(text.contains(r#""found": "added""#), "{text}");
        assert!(text.contains(r#""found": "evidence""#), "{text}");
        assert!(text.contains(r#""misses": 2"#), "{text}");
    }

    /// A real file (`%APPDATA%\Backspin\games.json`) in shape: version 1,
    /// `full_screen` and `store` entries, one switched off. The full-screen ones load as evidence
    /// and judged (their start check counts as passed), the store ones unjudged, none struck;
    /// the next save is version 2 and loads the same.
    #[test]
    fn the_owners_version_1_file_migrates_to_version_2() {
        let scratch = Scratch::new("games-v1-owner");
        let paths = scratch.paths();
        let v1 = br#"{
  "version": 1,
  "games": [
    {"id": "Lydia-s-New-Life", "name": "Lydia's New Life", "found": "full_screen",
     "executables": ["Lydia's New Life.exe"], "first_seen": 1794021814565,
     "last_seen": 1794021814565, "record": false},
    {"id": "FPSAimTrainer", "name": "FPSAimTrainer", "found": {"store": "steam"},
     "executables": ["FPSAimTrainer-Win64-Shipping.exe"], "first_seen": 1794182440520,
     "last_seen": 1794182440520, "record": true},
    {"id": "Lossless-Scaling", "name": "Lossless Scaling", "found": {"store": "steam"},
     "executables": ["LosslessScaling.exe"], "first_seen": 1795019968405,
     "last_seen": 1795019968405, "record": true},
    {"id": "T3-Code-Beta", "name": "T3 Code (Beta)", "found": "full_screen",
     "executables": ["T3 Code (Beta).exe"], "first_seen": 1795338098597,
     "last_seen": 1795359022121, "record": true}
  ]
}"#;
        atomic::write(&paths.detected_games_file(), v1).unwrap();
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let shape: Vec<_> = loaded
            .games
            .iter()
            .map(|g| (g.id.as_str(), g.found, g.record, g.judged, g.misses))
            .collect();
        let steam = Discovery::Store(GameStore::Steam);
        assert_eq!(
            shape,
            [
                ("Lydia-s-New-Life", Discovery::Evidence, false, true, 0),
                ("FPSAimTrainer", steam, true, false, 0),
                ("Lossless-Scaling", steam, true, false, 0),
                ("T3-Code-Beta", Discovery::Evidence, true, true, 0),
            ]
        );
        assert_eq!(read(&paths), loaded.games, "the app reads it the same");
        save(&paths, &loaded.games).unwrap();
        let text = fs::read_to_string(paths.detected_games_file()).unwrap();
        assert!(text.contains(r#""version": 2"#) && !text.contains("full_screen"), "{text}");
        assert_eq!(load(&paths).games, loaded.games, "version 2 keeps the store entries unjudged");
    }

    /// The same migration seen in the saved text only, so it runs on the code before version 2
    /// as well: a `full_screen` entry is saved as a judged `evidence` entry, a `store` entry
    /// unjudged.
    #[test]
    fn a_version_1_file_saves_its_full_screen_entries_as_judged_evidence() {
        let scratch = Scratch::new("games-v1-text");
        let paths = scratch.paths();
        let v1 = br#"{"version": 1, "games": [
    {"id": "Celeste", "name": "Celeste", "found": "full_screen", "executables": ["Celeste.exe"],
     "first_seen": 1, "last_seen": 2, "record": true},
    {"id": "Hades", "name": "Hades", "found": {"store": "steam"}, "executables": ["Hades.exe"],
     "first_seen": 1, "last_seen": 2, "record": true}]}"#;
        atomic::write(&paths.detected_games_file(), v1).unwrap();
        save(&paths, &load(&paths).games).unwrap();
        let text = fs::read_to_string(paths.detected_games_file()).unwrap();
        let celeste = text.find(r#""id": "Celeste""#).unwrap();
        let hades = text.find(r#""id": "Hades""#).unwrap();
        let (celeste, hades) = (&text[celeste..hades], &text[hades..]);
        assert!(text.contains(r#""version": 2"#), "{text}");
        assert!(celeste.contains(r#""found": "evidence""#), "{text}");
        assert!(celeste.contains(r#""judged": true"#), "{text}");
        assert!(hades.contains(r#""judged": false"#), "{text}");
    }

    #[test]
    fn a_damaged_file_moves_aside_and_loads_an_empty_list_with_a_note() {
        let scratch = Scratch::new("games-corrupt");
        let paths = scratch.paths();
        let file = paths.detected_games_file();
        atomic::write(&file, br#"{"version":1,"games":[{"id":"Hades","found":"steam"}]}"#).unwrap();
        assert_eq!(read(&paths), [], "a reader sees no games");
        assert!(file.exists(), "and leaves the file to the recorder");
        let loaded = load(&paths);
        assert_eq!(loaded.games, []);
        let Some(LoadNote::Corrupt { backup: Some(backup), .. }) = loaded.note else {
            panic!("expected a backup, got {:?}", loaded.note);
        };
        assert_eq!(backup.file_name().unwrap(), "games.json.corrupt-1");
        assert!(!file.exists());
    }

    #[test]
    fn the_version_1_fixture_loads_as_games_without_event_sources() {
        let scratch = Scratch::new("games-v1");
        let paths = scratch.paths();
        let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        let fixture =
            std::path::Path::new(&dir).join("tests").join("fixtures").join("games_v1.json");
        atomic::write(&paths.detected_games_file(), &fs::read(fixture).unwrap()).unwrap();
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let read: Vec<_> =
            loaded.games.iter().map(|g| (g.id.as_str(), g.found, g.record)).collect();
        assert_eq!(
            read,
            [
                ("FPSAimTrainer", Discovery::Store(GameStore::Steam), true),
                ("Celeste", Discovery::Evidence, false)
            ]
        );
        // A detected game starts without event sources.
        assert!(loaded.games.iter().all(|g| g.profile().sources.is_empty()));
    }

    #[test]
    fn a_newer_file_loads_and_a_game_without_a_switch_records() {
        let scratch = Scratch::new("games-newer");
        let paths = scratch.paths();
        let newer = br#"{"version":7,"source":"x","games":[{"id":"Hades","name":"Hades",
            "found":{"store":"epic"},"executables":["Hades.exe"],"first_seen":1,"last_seen":2,
            "icon":"h.png"}]}"#;
        atomic::write(&paths.detected_games_file(), newer).unwrap();
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let read = loaded.games.first().map(|g| (g.id.as_str(), g.found, g.record));
        assert_eq!(read, Some(("Hades", Discovery::Store(GameStore::Epic), true)));
    }
}
