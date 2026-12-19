//! A settings file from before the merge window went (rule `testing`, persistence formats): the
//! version 1 fixture holds a merge window of 5 s. It loads with the fight span, the watch and the
//! multi-kill tiers at their shipped values, so no game stores one, and every other value as
//! stored; the next save drops the field.

use std::path::Path;

use bsp_model::units::ByteSize;
use bsp_store::AppPaths;
use bsp_store::settings_file::{load, save};

#[test]
fn a_stored_merge_window_gives_way_to_the_shipped_grouping_and_leaves_with_the_next_save() {
    let root = std::env::temp_dir().join(format!("bsp-store-grouping-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let file = paths.settings_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs the tests");
    let fixture = Path::new(&crate_dir).join("tests/fixtures/settings_v1.json");
    std::fs::copy(fixture, &file).unwrap();

    let loaded = load(&paths);
    assert_eq!(loaded.note, None, "no section falls back");
    let games = &loaded.settings.auto_clips.games;
    assert!(!games.is_empty(), "the games that followed the file's rules hold them");
    for (game, own) in games {
        let game = game.as_str();
        assert_eq!((own.fight_span, own.watch), (None, None), "{game}: as shipped");
        let tiers = own.events.get("multi_kill").and_then(|choice| choice.tiers.as_ref());
        assert_eq!(tiers, None, "{game}: every tier, as shipped");
        assert_eq!(own.daily_budget, Some(ByteSize::from_gib(10)), "{game}: the rest as stored");
    }

    save(&paths, &loaded.settings).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("merge_window"), "{text}");
    assert!(!text.contains("fight_span"), "a shipped value is not stored: {text}");
    assert!(text.contains("\"daily_budget\""), "{text}");
    std::fs::remove_dir_all(root).unwrap();
}
