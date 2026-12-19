//! A settings file from before the least kills of a fight (rule `testing`, persistence
//! formats): the fixture `settings_tiers.json` holds the multi-kill tiers alone, on its global
//! level and in five games' own rules. It loads with every game clipping the fights it clipped,
//! and the next save writes each game's least count and tiers as its choices.

use std::path::PathBuf;

use bsp_model::game::GameId;
use bsp_model::settings::{AutoClipSettings, EventChoice};
use bsp_model::time::TimeSpan;
use bsp_store::AppPaths;
use bsp_store::settings_file::{load, save};
use serde_json::{Value, json};

/// The Multi-kill target ships on, with every tier and at least two kills.
const SHIPPED: (bool, [u32; 4], u32) = (true, [2, 3, 4, 5], 2);

/// What `game` stores for its Multi-kill target; nothing where every value is the shipped one.
fn multi_kill(auto: &AutoClipSettings, game: &str) -> EventChoice {
    let own = auto.games.get(&GameId::new(game));
    own.and_then(|own| own.events.get("multi_kill")).cloned().unwrap_or_default()
}

/// Whether a fight of `kills` kills was a multi-kill clip by the tiers the file held, as the
/// policy judged it before the least kills: the target on and the kills a chosen tier, five or
/// more counting as the last.
fn clipped_before(choice: &EventChoice, was_on: bool, kills: u32) -> bool {
    let tiers = choice.tiers.clone().unwrap_or_else(|| SHIPPED.1.to_vec());
    was_on && tiers.contains(&kills.min(5))
}

/// Whether it is one now: the target on and the kills at least its least count.
fn clips_now(choice: &EventChoice, kills: u32) -> bool {
    choice.enabled.unwrap_or(SHIPPED.0) && kills >= choice.least.unwrap_or(SHIPPED.2)
}

#[test]
fn tiers_alone_load_as_the_least_count_that_keeps_each_games_fights_and_save_as_choices() {
    let root = std::env::temp_dir().join(format!("bsp-store-fight-kills-{}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let file = paths.settings_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    std::fs::copy(manifest.join("tests/fixtures/settings_tiers.json"), &file).unwrap();

    let loaded = load(&paths);
    assert_eq!(loaded.note, None, "no section falls back");
    let auto = &loaded.settings.auto_clips;
    // The game, its least count, whether its Multi-kill target was on in the file, and whether
    // the least count clips exactly the fights the tiers clipped (not only at least those).
    let rows = [
        // No entry in the file: the global level's tiers, 2K to Ace.
        ("kovaaks", 2, true, true),
        ("the-finals", 3, true, true),
        ("cs2", 4, true, true),
        // 2K and 3K without 4K and Ace: a least count has no gap, so the fights above clip too.
        ("dota-2", 2, true, false),
        // No tier chosen: nothing was a multi-kill, so the target is off now.
        ("league-of-legends", 2, true, true),
        // The target was off: it stays off, with the least count its tier stands for.
        ("battlefield-6", 5, false, true),
    ];
    for (game, least, was_on, exact) in rows {
        let choice = multi_kill(auto, game);
        assert_eq!(choice.least.unwrap_or(SHIPPED.2), least, "{game}");
        for kills in 1..=12 {
            let (before, now) = (clipped_before(&choice, was_on, kills), clips_now(&choice, kills));
            assert!(!before || now, "{game}: a fight of {kills} kills still clips");
            assert!(!exact || before == now, "{game}: {kills} kills clip as before");
        }
    }
    let league = multi_kill(auto, "league-of-legends");
    assert_eq!(league.enabled, Some(false), "no tier: the target is off");
    let cs2 = multi_kill(auto, "cs2");
    assert_eq!(cs2.tiers.as_deref(), Some(&[4, 5][..]), "the tiers stay for its rounds");
    let finals = auto.games.get(&GameId::new("the-finals")).expect("THE FINALS' choices");
    assert_eq!(finals.fight_span, Some(TimeSpan::from_secs(60)), "the rest as stored");

    save(&paths, &loaded.settings).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for old in ["fight_kills", "multi_kill", "rules"] {
        let pointer = format!("/auto_clips/{old}");
        assert_eq!(saved.pointer(&pointer), None, "the global level's {old} goes: {saved}");
    }
    let own = saved.pointer("/auto_clips/games/the-finals/events/multi_kill");
    assert_eq!(own, Some(&json!({ "least": 3, "tiers": [3, 4, 5] })), "{saved}");
    let own = saved.pointer("/auto_clips/games/cs2/events/multi_kill");
    assert_eq!(own, Some(&json!({ "least": 4, "tiers": [4, 5] })), "{saved}");
    assert_eq!(load(&paths).settings, loaded.settings, "and the next load is the same");
    std::fs::remove_dir_all(root).unwrap();
}
