//! The files Backspin 0.7.3 leaves, read here and read by it again. `fixtures/from_main` was written
//! by the code of 0.7.3's line itself (commit 201215bd): settings with every value away from its
//! default that takes another one, its games, and two clips.
//!
//! What this holds: nothing of them is lost when they are read, and a write of ours says every one
//! of them again in the same words, so the older Backspin opens the folder afterwards as it left it.

use std::fs;
use std::path::PathBuf;

use bsp_store::library::catalogue::Catalogue;
use bsp_store::{AppPaths, games_file, library, settings_file};
use serde_json::Value;

const NOTHING: [&str; 0] = [];

/// A user's folders with the files of `fixtures/from_main`.
fn folders(case: &str) -> (PathBuf, AppPaths) {
    let root = std::env::temp_dir().join(format!("bsp-store-main-{}-{case}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let clips = paths.clips_dir().join("cs2");
    fs::create_dir_all(paths.config_dir()).expect("a folder");
    fs::create_dir_all(&clips).expect("a folder");
    let own = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs the test"));
    let from = own.join("tests/fixtures/from_main");
    fs::copy(from.join("settings.json"), paths.settings_file()).expect("a copy");
    fs::copy(from.join("games.json"), paths.detected_games_file()).expect("a copy");
    for clip in ["clip_copies.json", "clip_overlay.json"] {
        fs::copy(from.join(clip), clips.join(clip)).expect("a copy");
        fs::write(clips.join(clip).with_extension("mp4"), [7; 500]).expect("a copy");
    }
    (root, paths)
}

fn read(file: PathBuf) -> Value {
    serde_json::from_slice(&fs::read(file).expect("a file")).expect("JSON")
}

/// The places of what `now` lacks or says otherwise than `before`.
fn lost(before: &Value, now: &Value) -> Vec<String> {
    let mut found = Vec::new();
    look(before, now, "", &mut found);
    found
}

fn look(before: &Value, now: &Value, place: &str, found: &mut Vec<String>) {
    match (before, now) {
        (Value::Object(before), Value::Object(now)) => {
            for (key, value) in before {
                let place = format!("{place}/{key}");
                match now.get(key) {
                    Some(own) => look(value, own, &place, found),
                    None => found.push(place),
                }
            }
        }
        (Value::Array(before), Value::Array(now)) if before.len() == now.len() => {
            for (at, (value, own)) in before.iter().zip(now).enumerate() {
                look(value, own, &format!("{place}/{at}"), found);
            }
        }
        _ if before == now => {}
        _ => found.push(place.to_owned()),
    }
}

#[test]
fn settings_and_games_of_the_version_before_are_read_and_written_whole() {
    let (root, paths) = folders("settings");
    let before = (read(paths.settings_file()), read(paths.detected_games_file()));
    let (settings, games) = (settings_file::load(&paths), games_file::load(&paths));
    assert_eq!((settings.note, games.note), (None, None), "no section falls back");
    assert_ne!(games.games.len(), 0);
    settings_file::save(&paths, &settings.settings).unwrap();
    games_file::save(&paths, &games.games).unwrap();
    assert_eq!(lost(&before.0, &read(paths.settings_file())), NOTHING);
    assert_eq!(lost(&before.1, &read(paths.detected_games_file())), NOTHING);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn clips_of_the_version_before_are_read_and_written_whole() {
    let (root, paths) = folders("clips");
    let own = Catalogue::of(&paths);
    let entries = library::scan(&own).entries;
    assert_eq!(entries.len(), 2);
    for entry in &entries {
        let before = read(entry.sidecar_path.clone());
        let held = serde_json::to_value(&entry.sidecar).unwrap();
        assert_eq!(lost(&before, &held), NOTHING, "read");
        library::update_sidecar(&own, entry, |own| own.tags.push("again".to_owned())).unwrap();
        let mut now = lost(&before, &read(entry.sidecar_path.clone()));
        now.sort();
        assert_eq!(now, ["/tags", "/version"], "written");
        let written = read(entry.sidecar_path.clone());
        assert_eq!(written.get("began"), None, "nobody knows when it began, and nothing says so");
    }
    drop(own);
    fs::remove_dir_all(root).unwrap();
}
