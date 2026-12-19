//! The auto clip rules of settings version 3 on disk (rule `testing`, persistence
//! formats): a version 2 file, with a full rule set per game and a global one, saves as each
//! game's choices over the values it ships with, and a version 3 file keeps what it holds, an
//! event id no game declares among it. What each game's rules resolve to is tested where the
//! games' declarations are (`bsp-engine`, `control/settings_tests.rs`).

use std::path::{Path, PathBuf};

use bsp_store::AppPaths;
use bsp_store::settings_file::{load, save};
use serde_json::{Value, json};

/// A config folder of the test `case` with `content` as its settings file.
fn folder_with(case: &str, content: &[u8]) -> (PathBuf, AppPaths) {
    let root = std::env::temp_dir().join(format!("bsp-store-v3-{}-{case}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let file = paths.settings_file();
    std::fs::create_dir_all(root.join("config")).expect("the test's config folder");
    std::fs::write(file, content).expect("the test's settings file");
    (root, paths)
}

/// The settings file as the next save writes it, after a load without a note.
fn saved(paths: &AppPaths) -> Value {
    let loaded = load(paths);
    assert_eq!(loaded.note, None, "no section falls back");
    save(paths, &loaded.settings).expect("the settings save");
    assert_eq!(load(paths).settings, loaded.settings, "the saved file loads as the same");
    let bytes = std::fs::read(paths.settings_file()).expect("the saved file");
    serde_json::from_slice(&bytes).expect("the saved file is JSON")
}

/// `settings_v2.json`: a global level with assists on, the bookmark on with 25 s before it, at
/// least three kills in a fight and 30 s between clips; CS2 with deaths on and the tiers 3K to
/// Ace; Dota 2 with every shipped value; Fortnite with only the bookmark on; Battlefield 6 with
/// Kill on and Headshot off; no entry for the four other games version 2 shipped with sources.
/// The bookmark's rules go: the bookmark only marks.
#[test]
fn a_version_2_file_saves_as_each_games_choices() {
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs the tests");
    let fixture = Path::new(&crate_dir).join("tests/fixtures/settings_v2.json");
    let stored = std::fs::read(fixture).unwrap();
    let (root, paths) = folder_with("from-v2", &stored);
    let file = saved(&paths);

    // A game without an entry followed the global level and keeps what differed there.
    let followed = json!({
        "events": {
            "assist": { "enabled": true },
            "multi_kill": { "least": 3 }
        },
        "cooldown": 300_000_000
    });
    // The switch of every game leaves the file; it was on, so no game goes off.
    let auto_clips = json!({
        "games": {
            "aimlab": followed,
            "battlefield-6": {
                "events": { "kill": { "enabled": true }, "multi_kill": { "least": 3 } },
                "cooldown": 300_000_000
            },
            "cs2": {
                "events": { "death": { "enabled": true }, "multi_kill": { "tiers": [3, 4, 5] } },
                "cooldown": 300_000_000
            },
            "kovaaks": followed,
            "league-of-legends": followed,
            "the-finals": followed,
            "fortnite": {
                "events": {
                    "highscore": { "enabled": false },
                    "multi_kill": { "enabled": false }
                }
            }
        },
        "disabled_games": ["dota-2"],
        "verdict_labels": true
    });
    assert_eq!(file.pointer("/version"), Some(&json!(3)));
    assert_eq!(file.pointer("/auto_clips"), Some(&auto_clips), "{file:#}");
    let before: Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(file.pointer("/integrations"), before.pointer("/integrations"), "unchanged");
    std::fs::remove_dir_all(root).unwrap();
}

/// A version 3 file keeps every choice it holds: an id no game declares, a tier no streak
/// declares, a game nobody ships. The settings ignore them when a game's rules are resolved
/// (`bsp_model::settings`, module `auto_clips`), so a choice outlives a build that lacks its kind.
#[test]
fn a_version_3_file_keeps_the_choices_of_kinds_and_games_this_build_does_not_know() {
    let games = json!({
        "cs2": {
            "events": {
                "defuse": { "enabled": true, "post_roll": 60_000_000 },
                "multi_kill": { "least": 4, "tiers": [3, 9] }
            },
            "watch": 100_000_000
        },
        "a-game-of-tomorrow": { "events": { "lap": { "enabled": false } } }
    });
    let stored = json!({ "version": 3, "auto_clips": { "games": games } });
    let (root, paths) = folder_with("unknown", stored.to_string().as_bytes());
    let file = saved(&paths);
    assert_eq!(file.pointer("/auto_clips/games"), Some(&games), "{file:#}");
    std::fs::remove_dir_all(root).unwrap();
}
