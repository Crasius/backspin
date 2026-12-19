//! `settings.json` in the config folder: load with the damaged-file policy of
//! [`crate::json_file`], one step finer, and save atomically. Values pass through
//! [`Settings::normalized`] both ways.
//!
//! Finer: the file is read section by section (`recording`, `audio`, ...). A section that does
//! not decode (a hand-edited value of the wrong type) falls back to its defaults alone, and the
//! original file is copied to `settings.json.corrupt-<n>` with [`LoadNote::Repaired`] naming the
//! sections, instead of losing every other setting. A file that is not a JSON object at all is
//! moved aside as a whole ([`LoadNote::Corrupt`]). Missing fields and sections take their
//! defaults (files of older versions), unknown ones are ignored (files of newer versions).
//!
//! Older shapes: a field that changed its shape without a version step is rewritten into today's
//! before the sections decode (`migrate`), by the shape it has, so every load may run it. Since the
//! event-source model: `integrations.cs2_gsi` becomes `integrations.installed` (`true` is the CS2
//! integration installed). Since the game crates: `installed` lists games, not push APIs (`cs2_gsi`
//! is `cs2`, `dota2_gsi` is `dota-2`), and CS2's mode switches (`integrations.cs2.auto_clip_modes`)
//! are CS2's choices (`integrations.games.cs2.modes`, the same keys; `other` had no switch and
//! goes). A value of the wrong type stays wrong, so its section falls back and is reported as
//! before. A section that went (`owner_games`, the games the user added by program file) is
//! unknown, so it is ignored and leaves with the next save. A field that changed its meaning is
//! read in `bsp-model` by the shape of its section: the auto clip rules of version 1 (global rules
//! and per-game switches) and of version 2 (a full rule set per game and a global one) become each
//! game's choices over the values it ships with (`bsp_model::settings`, module `auto_clips::file`),
//! and rules written before the least kills of a fight get them from their multi-kill tiers. Since
//! add-ons: the cloud module's switch `cloud.enabled` is the switch of the add-on `cloud-s3`
//! (`addons.cloud-s3.enabled`), unless the file has that switch already; the rest of the `cloud`
//! section is the add-on's, which reads it once into its own settings file (`bsp_cloud::settings`),
//! and leaves this file with the next save. Since auto clips have only per-game switches: the
//! switch of every game, `auto_clips.enabled`, goes; set to `false`, it puts every game of the
//! catalog when the switch went (`GAMES_AT_D0166`) and every game the file names under `per_game`
//! or `auto_clips.games` into `auto_clips.disabled_games`, so no game makes auto clips the user had
//! switched off. The list is fixed: it describes the games of that build, as the version 2 step's
//! list does; a game added later had no clips of its own to keep off. A push game keeps its
//! integration installed, as it did under the switch; its own switch removes it. Since the bookmark
//! only marks: a game's choices for the bookmark's target
//! (`auto_clips.games.<game>.events.bookmark`) go, since no target is left for them; an older
//! shape's bookmark rule goes in the step to version 3 (`auto_clips::file`).
#![warn(clippy::string_slice, clippy::indexing_slicing)]

use std::io;

use bsp_model::addon::CLOUD_S3;
use bsp_model::event::BOOKMARK;
use bsp_model::settings::Settings;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::AppPaths;
use crate::atomic;
use crate::json_file::{LoadNote, copy_aside, read_existing, set_aside};

/// The settings and why they are not exactly the file's content, if they are not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsLoad {
    pub settings: Settings,
    pub note: Option<LoadNote>,
}

/// Loads the settings; never fails (module doc).
pub fn load(paths: &AppPaths) -> SettingsLoad {
    let path = paths.settings_file();
    let defaults = |note| SettingsLoad { settings: Settings::default(), note };
    let bytes = match read_existing(&path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return defaults(None),
        Err(note) => return defaults(Some(note)),
    };
    let sections = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(sections)) => sections,
        Ok(other) => {
            let error: serde_json::Error =
                serde::de::Error::custom(format!("expected an object, found {other}"));
            return defaults(Some(set_aside(&path, &error)));
        }
        Err(e) => return defaults(Some(set_aside(&path, &e))),
    };
    let (settings, lost) = from_sections(sections);
    let note = (!lost.is_empty())
        .then(|| LoadNote::Repaired { backup: copy_aside(&path), sections: lost });
    SettingsLoad { settings: settings.normalized(), note }
}

/// Saves the settings, normalised, atomically.
pub fn save(paths: &AppPaths, settings: &Settings) -> io::Result<()> {
    // The clone is the one copy `normalized` (which takes the value) needs; saves are rare.
    atomic::write_json(&paths.settings_file(), &settings.clone().normalized())
}

/// Every section of [`Settings`] by its key. The struct literal lists every field, so a new
/// field in `bsp-model` fails to compile here until it is read too.
fn from_sections(mut sections: Map<String, Value>) -> (Settings, Vec<String>) {
    migrate(&mut sections);
    let mut lost = Vec::new();
    let mut take = |key: &str| sections.remove(key).map(|v| (key.to_owned(), v));
    let settings = Settings {
        version: section(take("version"), &mut lost),
        recording: section(take("recording"), &mut lost),
        audio: section(take("audio"), &mut lost),
        per_game: section(take("per_game"), &mut lost),
        hotkeys: section(take("hotkeys"), &mut lost),
        storage: section(take("storage"), &mut lost),
        auto_clips: section(take("auto_clips"), &mut lost),
        integrations: section(take("integrations"), &mut lost),
        general: section(take("general"), &mut lost),
        library: section(take("library"), &mut lost),
        playback: section(take("playback"), &mut lost),
        addons: section(take("addons"), &mut lost),
        overlay: section(take("overlay"), &mut lost),
        export: section(take("export"), &mut lost),
    };
    (settings, lost)
}

/// Every game of the catalog when the switch of every game's auto clips went (module doc, Older
/// shapes), in the catalog's order.
const GAMES_AT_D0166: [&str; 17] = [
    "cs2",
    "the-finals",
    "battlefield-6",
    "valorant",
    "apex-legends",
    "fortnite",
    "overwatch",
    "league-of-legends",
    "rocket-league",
    "pubg",
    "rainbow-six-siege",
    "marvel-rivals",
    "deadlock",
    "dota-2",
    "kovaaks",
    "aimlab",
    "escape-from-tarkov",
];

/// Rewrites older shapes into today's (module doc, Older shapes).
fn migrate(sections: &mut Map<String, Value>) {
    migrate_cloud_switch(sections);
    migrate_auto_clips_switch(sections);
    migrate_bookmark_choices(sections);
    let Some(Value::Object(integrations)) = sections.get_mut("integrations") else { return };
    if let Some(cs2) = integrations.remove("cs2_gsi")
        && !integrations.contains_key("installed")
    {
        let installed = match cs2 {
            Value::Bool(true) => json!(["cs2"]),
            Value::Bool(false) => json!([]),
            wrong => wrong,
        };
        integrations.insert("installed".to_owned(), installed);
    }
    if let Some(Value::Array(installed)) = integrations.get_mut("installed") {
        for entry in installed.iter_mut() {
            if let Some(game) = entry.as_str().and_then(game_of_push_api) {
                *entry = json!(game);
            }
        }
    }
    if let Some(Value::Object(mut cs2)) = integrations.remove("cs2")
        && let Some(Value::Object(mut modes)) = cs2.remove("auto_clip_modes")
    {
        modes.remove("other");
        let games = integrations.entry("games").or_insert_with(|| json!({}));
        if let Value::Object(games) = games
            && !games.contains_key("cs2")
            && !modes.is_empty()
        {
            games.insert("cs2".to_owned(), json!({ "modes": modes }));
        }
    }
}

/// The cloud module's switch as the switch of the add-on that took its place (module doc).
fn migrate_cloud_switch(sections: &mut Map<String, Value>) {
    let Some(enabled) = sections.get("cloud").and_then(|cloud| cloud.get("enabled")).cloned()
    else {
        return;
    };
    let addons = sections.entry("addons").or_insert_with(|| json!({}));
    if let Value::Object(addons) = addons
        && !addons.contains_key(CLOUD_S3)
    {
        addons.insert(CLOUD_S3.to_owned(), json!({ "enabled": enabled }));
    }
}

/// The switch of every game's auto clips as each game's own (module doc, Older shapes).
fn migrate_auto_clips_switch(sections: &mut Map<String, Value>) {
    let keys = |value: Option<&Value>| -> Vec<String> {
        value
            .and_then(Value::as_object)
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default()
    };
    let own_games = keys(sections.get("per_game"));
    let Some(Value::Object(auto_clips)) = sections.get_mut("auto_clips") else { return };
    if auto_clips.remove("enabled") != Some(Value::Bool(false)) {
        return;
    }
    let mut games: Vec<String> = GAMES_AT_D0166.iter().map(|id| (*id).to_owned()).collect();
    games.extend(own_games);
    games.extend(keys(auto_clips.get("games")));
    let disabled = auto_clips.entry("disabled_games").or_insert_with(|| json!([]));
    let Value::Array(disabled) = disabled else { return };
    for game in games {
        let game = Value::String(game);
        if !disabled.contains(&game) {
            disabled.push(game);
        }
    }
}

/// Drops every game's choices for the bookmark's target, which went (module doc, Older shapes).
fn migrate_bookmark_choices(sections: &mut Map<String, Value>) {
    let games = sections.get_mut("auto_clips").and_then(|auto| auto.get_mut("games"));
    let Some(Value::Object(games)) = games else { return };
    for entry in games.values_mut() {
        if let Some(Value::Object(events)) = entry.get_mut("events") {
            events.remove(BOOKMARK.id);
        }
    }
}

/// The game of a push integration by its name before the game crates.
fn game_of_push_api(api: &str) -> Option<&'static str> {
    match api {
        "cs2_gsi" => Some("cs2"),
        "dota2_gsi" => Some("dota-2"),
        _ => None,
    }
}

fn section<T: DeserializeOwned + Default>(
    entry: Option<(String, Value)>,
    lost: &mut Vec<String>,
) -> T {
    let Some((key, value)) = entry else { return T::default() };
    serde_json::from_value(value).unwrap_or_else(|_| {
        lost.push(key);
        T::default()
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use bsp_model::addon::AddonSettings;
    use std::collections::BTreeSet;

    use bsp_model::game::{GameId, ModeDef};
    use bsp_model::settings::{
        AutoClipSettings, CaptureSource, HoverPreview, LibrarySettings, LibrarySort, Modifiers,
        RateControl, Theme,
    };
    use bsp_model::time::TimeSpan;
    use bsp_model::units::{Bitrate, ByteSize};

    use super::*;
    use crate::scratch::Scratch;

    fn fixture(name: &str) -> Vec<u8> {
        let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
        fs::read(Path::new(&dir).join("tests").join("fixtures").join(name)).unwrap()
    }

    fn write_settings(paths: &AppPaths, bytes: &[u8]) {
        atomic::write(&paths.settings_file(), bytes).unwrap();
    }

    /// The stored switch of the kind `id` among `game`'s auto clip choices; `None` where the
    /// target follows what ships.
    fn switch(auto: &AutoClipSettings, game: &str, id: &str) -> Option<bool> {
        auto.games.get(&GameId::new(game))?.events.get(id)?.enabled
    }

    #[test]
    fn a_missing_file_loads_defaults_without_a_note() {
        let scratch = Scratch::new("settings-missing");
        assert_eq!(
            load(&scratch.paths()),
            SettingsLoad { settings: Settings::default(), note: None }
        );
    }

    #[test]
    fn the_version_1_fixture_loads_every_value() {
        let scratch = Scratch::new("settings-v1");
        let paths = scratch.paths();
        write_settings(&paths, &fixture("settings_v1.json"));
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let s = loaded.settings;
        assert_eq!(s.recording.frame_rate, 240);
        assert_eq!(s.recording.rate_control, RateControl::Quality(19));
        assert_eq!(s.recording.capture, CaptureSource::Monitor);
        assert_eq!(s.recording.clip_length, TimeSpan::from_secs(60));
        assert_eq!(s.audio.microphone_device.as_deref(), Some("{0.0.1.00000000}.{mic}"));
        // The fixture holds 256 kbps from an older version; loading clamps it to the AAC top rate.
        assert_eq!(s.audio.bitrate, Bitrate::from_kbps(192));
        let save = s.hotkeys.binding(bsp_model::settings::HotkeyAction::SaveClip).unwrap();
        assert_eq!(save.modifiers, Modifiers::CTRL.union(Modifiers::SHIFT));
        assert_eq!(s.storage.clips_folder, Some(PathBuf::from(r"D:\Clips")));
        assert_eq!(s.storage.auto_clip_budget, ByteSize::from_gib(50));
        assert_eq!(s.storage.max_age_days, Some(30));
        // The file's one rule, deaths on, is the choice of each game that followed it.
        assert_eq!(switch(&s.auto_clips, "cs2", "death"), Some(true));
        assert_eq!(switch(&s.auto_clips, "dota-2", "death"), Some(true));
        assert_eq!(s.auto_clips.disabled_games, [GameId::new("valorant")]);
        assert!(!s.auto_clips.verdict_labels, "a file from before the opt-in reads as off (DT-10)");
        // `cs2_gsi: true` of an older version is the CS2 integration installed.
        assert_eq!(s.integrations.installed, BTreeSet::from([GameId::new("cs2")]));
        assert_eq!(s.general.theme, Theme::Light);
    }

    /// The user's own games went with "Other games", since every game records
    /// on its own. A file that still lists them loads without a repair note and loses the
    /// section on the next save.
    #[test]
    fn a_file_with_the_owners_own_games_loads_and_drops_them_on_the_next_save() {
        let scratch = Scratch::new("settings-own-games");
        let paths = scratch.paths();
        let v1 = fixture("settings_v1.json");
        let stored: Value = serde_json::from_slice(&v1).unwrap();
        assert!(stored.pointer("/owner_games/0/executables").is_some(), "the fixture holds one");
        write_settings(&paths, &v1);
        let loaded = load(&paths);
        assert_eq!(loaded.note, None, "no section falls back");
        assert_eq!(loaded.settings.general.theme, Theme::Light, "the rest as stored");
        save(&paths, &loaded.settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(file.pointer("/owner_games"), None, "the section goes");
        assert_eq!(load(&paths).settings, loaded.settings, "and the next load is the same");
    }

    /// The other apps and the microphone are each off unless the user turned them on.
    /// A file without the field reads it as off; a stored choice is kept, never migrated.
    #[test]
    fn the_optional_tracks_are_off_by_default_and_a_stored_choice_is_kept() {
        let defaults = Settings::default().audio;
        assert!(!defaults.system, "other apps: off by default");
        assert!(!defaults.microphone, "microphone: off by default");

        let scratch = Scratch::new("settings-other-apps");
        let paths = scratch.paths();
        write_settings(&paths, br#"{"audio":{"game":true,"microphone":true}}"#);
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        assert!(!loaded.settings.audio.system, "no field: off");
        assert!(loaded.settings.audio.microphone, "the stored microphone stays on");

        write_settings(&paths, &fixture("settings_other_apps.json"));
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        assert!(loaded.settings.audio.system, "an explicit true stays on");
        save(&paths, &loaded.settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(file.pointer("/audio/system"), Some(&Value::Bool(true)), "and is saved so");
    }

    /// A version 1 file's global rules were the rules of every game, and its per-game event
    /// switches a game's own copy of them with its switches. Both load as each game's choices over
    /// what ships and save in version 3's shape; a file from before the switches gives every game
    /// that followed it the same choices.
    #[test]
    fn version_1_rules_and_game_switches_load_as_each_games_choices_and_save_in_todays_shape() {
        let scratch = Scratch::new("settings-game-events");
        let paths = scratch.paths();
        write_settings(&paths, &fixture("settings_v1.json"));
        let before = load(&paths).settings.auto_clips;
        let cs2 = before.games.get(&GameId::new("cs2")).expect("CS2 followed the global rules");
        assert_eq!(before.games.len(), 7, "the games version 2 shipped with sources");
        assert!(before.games.values().all(|own| own == cs2), "before the switches: one rule set");
        assert_eq!(before.disabled_games, [GameId::new("valorant")], "the rest as stored");

        write_settings(&paths, &fixture("settings_game_events.json"));
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let auto = &loaded.settings.auto_clips;
        // Version 1 clipped two kills and more; kills were on globally and in THE FINALS. The
        // Multi-kill target ships on, so only CS2, whose kills were off, holds a choice for it.
        let multi = |game: &str| switch(auto, game, "multi_kill");
        assert_eq!((multi("cs2"), switch(auto, "cs2", "death")), (Some(false), Some(true)));
        assert_eq!((multi("the-finals"), switch(auto, "the-finals", "death")), (None, None));
        let own = |game: &str| auto.games.get(&GameId::new(game));
        assert_eq!(multi("dota-2"), None, "no switches: the global rules");
        assert_eq!(own("dota-2"), own("league-of-legends"), "as every game without switches");
        assert_eq!(switch(auto, "the-finals", "kill"), None, "a kill alone never clipped");
        save(&paths, &loaded.settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(file.pointer("/version"), Some(&json!(3)));
        for old in ["game_events", "min_kills", "rules", "multi_kill"] {
            let pointer = format!("/auto_clips/{old}");
            assert_eq!(file.pointer(&pointer), None, "the global level's {old} goes: {file}");
        }
        let cs2 = file.pointer("/auto_clips/games/cs2/events/multi_kill/enabled");
        assert_eq!(cs2, Some(&json!(false)), "{file}");
        assert_eq!(load(&paths).settings, loaded.settings, "and the next load is the same");
    }

    /// The switch of every game went. A file with it off loads with every game of the
    /// catalog and every game it names off, beside the games it had off already, and saves
    /// without the switch; a file with it on or without it loads as stored.
    #[test]
    fn an_old_files_switch_of_every_game_off_switches_every_game_off() {
        let scratch = Scratch::new("settings-every-game");
        let paths = scratch.paths();
        write_settings(
            &paths,
            br#"{"auto_clips":{"enabled":false,"disabled_games":["valorant"],
                "games":{"a-game-of-tomorrow":{"watch":100000000}}},
                "per_game":{"my-game":{}}}"#,
        );
        let loaded = load(&paths);
        assert_eq!(loaded.note, None, "no section falls back");
        let off = &loaded.settings.auto_clips.disabled_games;
        assert_eq!(off.first(), Some(&GameId::new("valorant")), "the stored one first: {off:?}");
        for game in GAMES_AT_D0166.iter().copied().chain(["a-game-of-tomorrow", "my-game"]) {
            let count = off.iter().filter(|id| id.as_str() == game).count();
            assert_eq!(count, 1, "{game} is off once: {off:?}");
        }
        assert_eq!(off.len(), GAMES_AT_D0166.len() + 2);
        save(&paths, &loaded.settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(file.pointer("/auto_clips/enabled"), None, "the switch goes: {file}");
        assert_eq!(load(&paths).settings, loaded.settings, "and the next load is the same");

        for stored in [
            &br#"{"auto_clips":{"enabled":true,"disabled_games":["valorant"]}}"#[..],
            br#"{"auto_clips":{"disabled_games":["valorant"]}}"#,
        ] {
            write_settings(&paths, stored);
            let loaded = load(&paths);
            assert_eq!(loaded.note, None);
            let off = &loaded.settings.auto_clips.disabled_games;
            assert_eq!(off, &[GameId::new("valorant")], "nothing changes");
        }
    }

    /// The bookmark only marks, so its target went. A version 3 file with a game's
    /// bookmark choice loads without a repair note and without it, keeps the game's other
    /// choices, and saves without it; an entry that held nothing else goes.
    #[test]
    fn a_files_bookmark_choices_go_and_the_rest_of_each_game_stays() {
        let scratch = Scratch::new("settings-bookmark");
        let paths = scratch.paths();
        write_settings(
            &paths,
            br#"{"auto_clips":{"games":{
                "cs2":{"events":{"bookmark":{"enabled":true,"pre_roll":250000000},
                    "kill":{"enabled":true}},"watch":100000000},
                "fortnite":{"events":{"bookmark":{"enabled":true}}}}}}"#,
        );
        let loaded = load(&paths);
        assert_eq!(loaded.note, None, "no section falls back");
        let auto = &loaded.settings.auto_clips;
        assert_eq!(switch(auto, "cs2", "bookmark"), None, "the bookmark's choice goes");
        assert_eq!(switch(auto, "cs2", "kill"), Some(true), "the game's other choices stay");
        let watch = auto.games.get(&GameId::new("cs2")).and_then(|own| own.watch);
        assert_eq!(watch, Some(TimeSpan::from_secs(10)));
        assert!(!auto.has_own_rules(&GameId::new("fortnite")), "nothing else: the entry goes");
        save(&paths, &loaded.settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        let auto_clips = file.pointer("/auto_clips").map(Value::to_string).unwrap_or_default();
        assert!(!auto_clips.contains("bookmark"), "{auto_clips}");
        assert_eq!(load(&paths).settings, loaded.settings, "and the next load is the same");
    }

    #[test]
    fn the_library_choices_load_and_save_and_a_wrong_one_falls_back_alone() {
        let scratch = Scratch::new("settings-library");
        let paths = scratch.paths();
        write_settings(&paths, br#"{"library":{"best_clip_big":false,"sort":"oldest_first"}}"#);
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let library = &loaded.settings.library;
        assert!(!library.best_clip_big);
        assert_eq!(library.sort, LibrarySort::OldestFirst);
        assert_eq!(library.hover_preview, HoverPreview::Moments, "missing: the default");
        save(&paths, &loaded.settings).unwrap();
        assert_eq!(load(&paths).settings, loaded.settings, "saved as loaded");

        let wrong = br#"{"library":{"hover_preview":"sometimes"},"general":{"theme":"light"}}"#;
        write_settings(&paths, wrong);
        let loaded = load(&paths);
        assert_eq!(loaded.settings.library, LibrarySettings::default());
        assert_eq!(loaded.settings.general.theme, Theme::Light);
        let Some(LoadNote::Repaired { sections, .. }) = loaded.note else {
            panic!("expected a repair note, got {:?}", loaded.note);
        };
        assert_eq!(sections, ["library"]);
    }

    /// A file without the add-ons' section has every add-on off; an old file's cloud
    /// switch is the switch of `cloud-s3`, and the rest of its cloud section leaves with the next
    /// save; a damaged section falls back to all off alone.
    #[test]
    fn an_old_files_cloud_switch_is_the_switch_of_the_s3_add_on() {
        let scratch = Scratch::new("settings-addons");
        let paths = scratch.paths();
        write_settings(&paths, br#"{"general":{"theme":"light"}}"#);
        let loaded = load(&paths);
        assert_eq!((loaded.note, &loaded.settings.addons), (None, &AddonSettings::default()));
        let old = br#"{"cloud":{"enabled":true,"upload_after":{"count":0,"unit":"weeks"},
            "targets":[{"id":"r2","name":"R2","kind":{"type":"s3","bucket":"clips"}}]}}"#;
        write_settings(&paths, old);
        let loaded = load(&paths);
        assert!(loaded.settings.addons.enabled(CLOUD_S3) && loaded.note.is_none());
        save(&paths, &loaded.settings).unwrap();
        let saved = fs::read_to_string(paths.settings_file()).unwrap();
        assert!(!saved.contains("\"cloud\"") && !saved.contains("targets"), "{saved}");
        assert_eq!(load(&paths).settings, loaded.settings, "saved as loaded");

        let both = br#"{"cloud":{"enabled":true},"addons":{"cloud-s3":{"enabled":false}}}"#;
        write_settings(&paths, both);
        assert!(!load(&paths).settings.addons.enabled(CLOUD_S3), "the new switch wins");
        write_settings(&paths, br#"{"cloud":{"upload_after":{"count":2}}}"#);
        assert!(!load(&paths).settings.addons.enabled(CLOUD_S3), "no switch, off");

        write_settings(
            &paths,
            br#"{"addons":{"cloud-s3":{"enabled":"yes"}},"general":{"theme":"light"}}"#,
        );
        let loaded = load(&paths);
        assert_eq!(loaded.settings.addons, AddonSettings::default());
        assert_eq!(loaded.settings.general.theme, Theme::Light);
        let Some(LoadNote::Repaired { sections, .. }) = loaded.note else {
            panic!("expected a repair note, got {:?}", loaded.note);
        };
        assert_eq!(sections, ["addons"]);
    }

    /// The game's track is always recorded, so `audio.game` went. A file from before
    /// loads with either value and loses the field on the next save.
    #[test]
    fn a_file_with_the_old_game_track_switch_loads_and_drops_it_on_the_next_save() {
        let scratch = Scratch::new("settings-game-track");
        let paths = scratch.paths();
        for (name, system, microphone) in [
            ("settings_other_apps.json", true, false),
            ("settings_game_track_off.json", false, true),
        ] {
            write_settings(&paths, &fixture(name));
            let loaded = load(&paths);
            assert_eq!(loaded.note, None, "{name}: no section falls back");
            let audio = &loaded.settings.audio;
            assert_eq!((audio.system, audio.microphone), (system, microphone), "{name}");
            save(&paths, &loaded.settings).unwrap();
            let file: Value =
                serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
            assert_eq!(file.pointer("/audio/game"), None, "{name}: the field goes");
            assert_eq!(file.pointer("/audio/microphone"), Some(&Value::Bool(microphone)));
        }
    }

    #[test]
    fn the_cs2_switch_before_event_sources_loads_as_installed_and_a_wrong_type_still_falls_back() {
        let scratch = Scratch::new("settings-sources");
        let paths = scratch.paths();
        write_settings(&paths, br#"{"integrations":{"cs2_gsi":false,"gsi_port":50000}}"#);
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        assert_eq!(loaded.settings.integrations.installed, BTreeSet::new());
        assert_eq!(loaded.settings.integrations.gsi_port, 50_000);

        write_settings(
            &paths,
            br#"{"integrations":{"cs2_gsi":"yes"},"general":{"theme":"light"}}"#,
        );
        let loaded = load(&paths);
        assert_eq!(loaded.settings.integrations, Settings::default().integrations);
        assert_eq!(loaded.settings.general.theme, Theme::Light);
        let Some(LoadNote::Repaired { sections, .. }) = loaded.note else {
            panic!("expected a repair note, got {:?}", loaded.note);
        };
        assert_eq!(sections, ["integrations"]);
    }

    /// A file from before the game crates names push APIs and keeps CS2's mode switches
    /// in a section of its own; it loads as the same choices, kept per game, and saves so.
    #[test]
    fn push_apis_and_cs2_modes_from_before_the_game_crates_load_as_the_games_choices() {
        let scratch = Scratch::new("settings-game-crates");
        let paths = scratch.paths();
        write_settings(
            &paths,
            br#"{"integrations":{"installed":["cs2_gsi","dota2_gsi"],"gsi_port":52318,
                "cs2":{"auto_clip_modes":{"deathmatch":true,"wingman":false,"other":false}}}}"#,
        );
        let loaded = load(&paths);
        assert_eq!(loaded.note, None, "no section falls back");
        let integrations = &loaded.settings.integrations;
        let games = BTreeSet::from([GameId::new("cs2"), GameId::new("dota-2")]);
        assert_eq!(integrations.installed, games);
        assert_eq!(integrations.gsi_port, 52_318);
        let cs2 = GameId::new("cs2");
        let mode = |key, on_by_default, switch| ModeDef {
            key,
            label: key,
            in_a_match: key,
            on_by_default,
            switch,
        };
        assert!(integrations.auto_clips_in(&cs2, &mode("deathmatch", false, true)));
        assert!(!integrations.auto_clips_in(&cs2, &mode("wingman", true, true)));
        assert!(integrations.auto_clips_in(&cs2, &mode("competitive", true, true)), "a default");
        let modes = &integrations.games[&cs2].modes;
        assert_eq!(modes.get("other"), None, "a mode without a switch keeps no choice");

        save(&paths, &loaded.settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(file.pointer("/integrations/cs2"), None, "the old section goes");
        assert_eq!(file.pointer("/integrations/installed"), Some(&json!(["cs2", "dota-2"])));
        assert_eq!(file.pointer("/integrations/games/cs2/modes/deathmatch"), Some(&json!(true)));
        assert_eq!(load(&paths).settings, loaded.settings, "and the next load is the same");
    }

    /// The player's 4:4:4 answers and the wish load and save; a file without them has
    /// neither.
    #[test]
    fn the_players_full_chroma_answers_and_the_wish_load_and_save() {
        use bsp_model::control::{CodecSupport, FullChroma, PlaybackSupport};

        let scratch = Scratch::new("settings-playback");
        let paths = scratch.paths();
        let mut settings = Settings::default();
        assert!(!settings.recording.full_chroma && settings.playback.is_empty());
        save(&paths, &settings).unwrap();
        let file: Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(file.pointer("/playback"), None, "no answer: no section");
        settings.recording.full_chroma = true;
        settings.playback = vec![PlaybackSupport {
            gpu: "NVIDIA GeForce RTX 5090".to_owned(),
            driver: 0x0020_0000_0010_0835,
            full_chroma: FullChroma { hevc: CodecSupport::TenBit, ..FullChroma::default() },
        }];
        save(&paths, &settings).unwrap();
        let loaded = load(&paths);
        assert_eq!((loaded.note, &loaded.settings), (None, &settings));
    }

    #[test]
    fn partial_and_newer_files_load_with_defaults_for_the_rest() {
        let scratch = Scratch::new("settings-partial");
        let paths = scratch.paths();
        // No version (older), one field of one section, plus a section and a field we do not know.
        write_settings(
            &paths,
            br#"{"recording":{"frame_rate":60,"av2":true},"rewind":{"on":true}}"#,
        );
        let loaded = load(&paths);
        assert_eq!(loaded.note, None);
        let mut expected = Settings::default();
        expected.recording.frame_rate = 60;
        assert_eq!(loaded.settings, expected);
    }

    #[test]
    fn a_wrong_typed_section_falls_back_alone_and_keeps_a_copy() {
        let scratch = Scratch::new("settings-repair");
        let paths = scratch.paths();
        let original = br#"{"recording":{"frame_rate":"fast"},"general":{"theme":"light"}}"#;
        write_settings(&paths, original);
        let loaded = load(&paths);
        assert_eq!(loaded.settings.recording, Settings::default().recording);
        assert_eq!(loaded.settings.general.theme, Theme::Light);
        let Some(LoadNote::Repaired { backup: Some(backup), sections }) = loaded.note else {
            panic!("expected a repair note, got {:?}", loaded.note);
        };
        assert_eq!(sections, ["recording"]);
        assert_eq!(fs::read(backup).unwrap(), original);
    }

    #[test]
    fn a_file_that_is_not_an_object_moves_aside_and_loads_defaults() {
        let scratch = Scratch::new("settings-corrupt");
        let paths = scratch.paths();
        for bytes in [&b"[1, 2]"[..], b"\x00\xffnot json"] {
            write_settings(&paths, bytes);
            let loaded = load(&paths);
            assert_eq!(loaded.settings, Settings::default());
            assert!(matches!(loaded.note, Some(LoadNote::Corrupt { backup: Some(_), .. })));
            assert!(!paths.settings_file().exists());
        }
    }

    #[test]
    fn values_are_normalised_on_load_and_on_save() {
        let scratch = Scratch::new("settings-normalise");
        let paths = scratch.paths();
        write_settings(&paths, br#"{"recording":{"frame_rate":1000}}"#);
        assert_eq!(load(&paths).settings.recording.frame_rate, 240);
        let mut s = Settings::default();
        s.recording.frame_rate = 1;
        save(&paths, &s).unwrap();
        let saved: Settings =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(saved.recording.frame_rate, 30);
        assert_eq!(load(&paths).settings, saved);
    }
}
