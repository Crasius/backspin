//! The auto clip settings on kinds the tests declare: `ROUNDS` is a game with rounds whose
//! streak declares the tiers 2 to 5, `FIGHTS` one whose streak goes by the least count alone.
//! Their ids are the names version 2's files use, so the files of the older shapes resolve
//! through them too.

use super::*;
use crate::event::{ClipDefault, Mark, Words};

const fn kind(
    id: &'static str,
    clip: ClipDefault,
    role: Role,
    counts_as: Option<&'static str>,
) -> EventDef {
    EventDef {
        id,
        words: Words { one: "", many: "", title: "", hint: None },
        value: None,
        mark: Mark::Plain,
        clip,
        role,
        counts_as,
        weight: 0,
    }
}

const TIERS: Role = Role::Streak { of: "kill", tiers: &[2, 3, 4, 5] };
const LEAST: Role = Role::Streak { of: "kill", tiers: &[] };
static MULTI_KILL: EventDef = kind("multi_kill", ClipDefault::new(true, 12, 4), TIERS, None);
static FIGHT: EventDef = kind("multi_kill", ClipDefault::new(true, 12, 4), LEAST, None);
static KILL: EventDef = kind("kill", ClipDefault::new(false, 10, 3), Role::Moment, None);
static HEADSHOT: EventDef =
    kind("headshot", ClipDefault::new(false, 10, 3), Role::Moment, Some("kill"));
static ONE_TAP: EventDef =
    kind("one_tap", ClipDefault::new(false, 10, 3), Role::Moment, Some("headshot"));
static DEATH: EventDef = kind("death", ClipDefault::new(false, 10, 3), Role::Moment, None);
static REVIVE: EventDef = kind("revive", ClipDefault::new(false, 8, 3), Role::Moment, None);

const ROUNDS: &[&EventDef] = &[&MULTI_KILL, &HEADSHOT, &ONE_TAP, &KILL, &DEATH];
const FIGHTS: &[&EventDef] = &[&FIGHT, &KILL, &REVIVE];

fn load(json: &str) -> AutoClipSettings {
    serde_json::from_str(json).unwrap()
}

fn secs(secs: i64) -> TimeSpan {
    TimeSpan::from_secs(secs)
}

fn game(id: &str) -> GameId {
    GameId::new(id)
}

/// The target of `id` in `table`.
fn target<'a>(table: &'a RuleTable, id: &str) -> &'a Target {
    table.target(id).unwrap_or_else(|| panic!("the table holds `{id}`"))
}

/// The streak of the target `multi_kill` in `table`.
fn streak(table: &RuleTable) -> &Streak {
    target(table, "multi_kill").streak.as_ref().expect("a streak")
}

/// Whether version 2's tiers `tiers` made `kills` kills a multi-kill: five or more were Ace.
fn tiers_matched(tiers: &[u32], kills: u32) -> bool {
    tiers.contains(&kills.min(5))
}

#[test]
fn a_game_ships_with_one_target_per_declared_kind_and_none_for_the_bookmark() {
    let table = AutoClipSettings::default().rules_for(&game("cs2"), ROUNDS);
    let ids: Vec<&str> = table.targets().iter().map(|target| target.def.id).collect();
    assert_eq!(ids, ["multi_kill", "headshot", "one_tap", "kill", "death"]);
    assert_eq!(table, RuleTable::shipped(ROUNDS));
    let on: Vec<&str> =
        table.targets().iter().filter(|target| target.enabled).map(|t| t.def.id).collect();
    assert_eq!(on, ["multi_kill"], "as the kinds declare");
    assert_eq!(target(&table, "one_tap").counts_as, ["headshot", "kill"], "the nearest first");
    assert_eq!(target(&table, "kill").counts_as, [""; 0]);
    let multi = streak(&table);
    assert_eq!((multi.of, multi.tiers(), multi.least), ("kill", &[2, 3, 4, 5][..], 2));
    assert_eq!((table.fight_span, table.watch, table.cooldown), (secs(90), secs(30), secs(0)));
    assert_eq!(table.daily_budget, ByteSize::from_gib(100));
    let none = AutoClipSettings::default().rules_for(&game("valorant"), &[]);
    assert_eq!(none.targets().len(), 0, "a game without kinds: no target, the bookmark neither");
    assert_eq!(load("{}"), AutoClipSettings::default());
}

/// A streak's condition: in a round of a game that declares tiers the count is a
/// chosen tier, everything from the last tier up counting as it; in a fight, and in a game
/// without tiers, the count reaches the least count.
#[test]
fn a_streak_goes_by_its_tiers_in_a_round_and_by_its_least_count_elsewhere() {
    let mut table = RuleTable::shipped(ROUNDS);
    let multi = table.target_mut("multi_kill").and_then(|target| target.streak.as_mut()).unwrap();
    multi.set_tier(2, false);
    multi.set_tier(4, false);
    multi.set_tier(9, true);
    multi.least = 4;
    assert_eq!(multi.tiers(), [3, 5], "each tier its own choice, an undeclared count ignored");
    let round: Vec<u32> = (0..8).filter(|count| multi.is_met(*count, true)).collect();
    assert_eq!(round, [3, 5, 6, 7], "exactly the chosen tiers; five or more are the last one");
    let fight: Vec<u32> = (0..8).filter(|count| multi.is_met(*count, false)).collect();
    assert_eq!(fight, [4, 5, 6, 7], "a fight ignores the tiers");
    let fights = RuleTable::shipped(FIGHTS);
    let rounds_without_tiers: Vec<u32> =
        (0..5).filter(|count| streak(&fights).is_met(*count, true)).collect();
    assert_eq!(rounds_without_tiers, [2, 3, 4], "no tiers declared: the least count");
}

#[test]
fn a_change_is_stored_while_it_differs_from_the_shipped_value_and_leaves_with_it() {
    let (cs2, finals) = (game("cs2"), game("the-finals"));
    let mut settings = AutoClipSettings::default();
    settings.edit(&cs2, ROUNDS, |table| {
        let kill = table.target_mut("kill").unwrap();
        kill.enabled = true;
        kill.pre_roll = secs(15);
        let multi = table.target_mut("multi_kill").unwrap();
        multi.streak.as_mut().unwrap().set_tier(2, false);
        table.cooldown = secs(30);
    });
    let json = serde_json::to_value(&settings).unwrap();
    let stored = serde_json::json!({
        "events": {
            "kill": { "enabled": true, "pre_roll": 150_000_000 },
            "multi_kill": { "tiers": [3, 4, 5] }
        },
        "cooldown": 300_000_000
    });
    assert_eq!(json.pointer("/games/cs2"), Some(&stored), "only what changed");
    assert_eq!(json.pointer("/rules"), None, "no global level");
    assert_eq!(load(&json.to_string()), settings, "it loads as saved");
    let table = settings.rules_for(&cs2, ROUNDS);
    let kill = target(&table, "kill");
    assert_eq!((kill.enabled, kill.pre_roll, kill.post_roll), (true, secs(15), secs(3)));
    assert_eq!(streak(&table).tiers(), [3, 4, 5]);
    let other = settings.rules_for(&finals, FIGHTS);
    assert_eq!(other, RuleTable::shipped(FIGHTS), "another game follows what ships");
    assert!(settings.has_own_rules(&cs2) && !settings.has_own_rules(&finals));

    settings.edit(&cs2, ROUNDS, |table| {
        let kill = table.target_mut("kill").unwrap();
        kill.enabled = false;
        kill.pre_roll = secs(10);
        table.cooldown = secs(0);
    });
    let own = &settings.games[&cs2];
    assert_eq!(own.events.keys().collect::<Vec<_>>(), ["multi_kill"], "back at what ships");
    assert_eq!(own.cooldown, None);
    settings.edit(&cs2, ROUNDS, |table| {
        let multi = table.target_mut("multi_kill").unwrap();
        multi.streak.as_mut().unwrap().set_tier(2, true);
    });
    assert_eq!(settings, AutoClipSettings::default(), "the last choice takes the entry with it");
    let plain = serde_json::to_value(&settings).unwrap();
    assert_eq!(plain.pointer("/games"), None, "no entry, no field");
}

/// An id the game does not declare and a tier its streak does not declare stay in the file and
/// change nothing, also through a change of another value.
#[test]
fn an_undeclared_id_and_an_undeclared_tier_are_kept_and_ignored() {
    let file = r#"{"games":{"the-finals":{"events":{
        "headshot":{"enabled":true},
        "multi_kill":{"tiers":[3,7],"least":4},
        "kill":{"enabled":true}}}}}"#;
    let finals = game("the-finals");
    let mut settings = load(file);
    let table = settings.rules_for(&finals, FIGHTS);
    assert!(table.target("headshot").is_none(), "no target of a kind the game lacks");
    assert_eq!(streak(&table).tiers(), [0; 0], "no tier is declared");
    assert_eq!(streak(&table).least, 4);
    let as_rounds = settings.rules_for(&finals, ROUNDS);
    assert_eq!(streak(&as_rounds).tiers(), [3], "7 is no declared tier");

    settings.edit(&finals, FIGHTS, |table| table.target_mut("kill").unwrap().enabled = false);
    let events = &settings.games[&finals].events;
    assert_eq!(events["headshot"].enabled, Some(true), "kept");
    assert_eq!(events["multi_kill"].tiers.as_deref(), Some(&[3, 7][..]), "kept as stored");
    assert!(!events.contains_key("kill"), "the changed one went back to what ships");
    assert_eq!(load(&serde_json::to_string(&settings).unwrap()), settings);
}

/// "Copy rules from" and "Reset to defaults" (module doc, Changes): a copy takes the grouping
/// values and every kind both games declare, and leaves the target's other
/// kinds alone.
#[test]
fn a_copy_takes_the_grouping_and_the_shared_kinds_and_a_reset_drops_the_entry() {
    let (cs2, finals) = (game("cs2"), game("the-finals"));
    let mut settings = AutoClipSettings::default();
    settings.edit(&cs2, ROUNDS, |table| {
        table.target_mut("kill").unwrap().enabled = true;
        table.target_mut("death").unwrap().enabled = true;
        let multi = table.target_mut("multi_kill").and_then(|t| t.streak.as_mut()).unwrap();
        multi.least = 5;
        multi.set_tier(2, false);
        table.cooldown = secs(30);
    });
    settings.edit(&finals, FIGHTS, |table| table.target_mut("revive").unwrap().enabled = true);

    settings.copy_rules((&cs2, ROUNDS), (&finals, FIGHTS));
    let table = settings.rules_for(&finals, FIGHTS);
    assert!(target(&table, "kill").enabled, "shared");
    assert!(target(&table, "revive").enabled, "its own kind stays as it was");
    assert_eq!((streak(&table).least, table.cooldown), (5, secs(30)));
    assert!(!settings.games[&finals].events.contains_key("death"), "not a kind of the target");

    // Back from a game without tiers: the least count comes along, the tiers stay.
    settings.edit(&finals, FIGHTS, |table| {
        table.target_mut("multi_kill").and_then(|t| t.streak.as_mut()).unwrap().least = 3;
    });
    settings.copy_rules((&finals, FIGHTS), (&cs2, ROUNDS));
    let table = settings.rules_for(&cs2, ROUNDS);
    assert_eq!((streak(&table).least, streak(&table).tiers()), (3, &[3, 4, 5][..]));
    assert!(target(&table, "death").enabled, "not a kind of the source: untouched");

    let before = settings.clone();
    settings.copy_rules((&cs2, ROUNDS), (&cs2, ROUNDS));
    assert_eq!(settings, before, "a copy onto itself changes nothing");
    settings.copy_rules((&game("dota-2"), FIGHTS), (&finals, FIGHTS));
    let table = settings.rules_for(&finals, FIGHTS);
    assert_eq!(table, RuleTable::shipped(FIGHTS), "from a game that follows what ships");
    assert!(!settings.has_own_rules(&finals), "so no choice is left");

    settings.reset_rules(&cs2);
    assert_eq!(settings, AutoClipSettings::default());
}

/// `file`'s module doc, The step from version 2: a full rule set becomes the choices that
/// differ from what version 2 shipped. A game with an entry keeps its values, each of the
/// seven games version 2 shipped with sources that has none gets the global ones, `clutch`
/// and the bookmark's rule go (the bookmark is no target), and no other game gets an
/// entry.
#[test]
fn a_version_2_file_keeps_per_game_only_what_differed_from_its_shipped_values() {
    let file = r#"{"enabled":true,
        "rules":{
            "kill":{"enabled":true,"pre_roll":100000000,"post_roll":30000000},
            "headshot":{"enabled":false,"pre_roll":100000000,"post_roll":30000000},
            "one_tap":{"enabled":false,"pre_roll":100000000,"post_roll":30000000},
            "assist":{"enabled":false,"pre_roll":80000000,"post_roll":30000000},
            "revive":{"enabled":false,"pre_roll":80000000,"post_roll":30000000},
            "death":{"enabled":false,"pre_roll":100000000,"post_roll":30000000},
            "multi_kill":{"enabled":true,"pre_roll":120000000,"post_roll":40000000},
            "clutch":{"enabled":false,"pre_roll":300000000,"post_roll":40000000},
            "round_win":{"enabled":false,"pre_roll":150000000,"post_roll":40000000},
            "match_win":{"enabled":false,"pre_roll":200000000,"post_roll":50000000},
            "highscore":{"enabled":true,"pre_roll":50000000,"post_roll":60000000},
            "bookmark":{"enabled":true,"pre_roll":250000000,"post_roll":50000000}},
        "multi_kill":[2,3,4,5],"fight_kills":3,
        "fight_span":900000000,"watch":300000000,"cooldown":0,"daily_budget":107374182400,
        "games":{
            "cs2":{"multi_kill":[3,4,5],"cooldown":300000000},
            "my-game":{"fight_span":600000000}},
        "disabled_games":["dota-2"],"verdict_labels":true}"#;
    let settings = load(file);
    assert_eq!(settings.disabled_games, [game("dota-2")]);
    assert!(settings.verdict_labels, "the switch as stored");
    let followers =
        ["aimlab", "battlefield-6", "dota-2", "kovaaks", "league-of-legends", "the-finals"];
    let with_entry: Vec<&str> = settings.games.keys().map(GameId::as_str).collect();
    let mut expected = followers.to_vec();
    expected.extend(["cs2", "my-game"]);
    expected.sort_unstable();
    assert_eq!(with_entry, expected, "the seven and the file's own entries, no other game");

    let global = serde_json::json!({
        "events": { "kill": { "enabled": true }, "multi_kill": { "least": 3 } }
    });
    for follower in followers {
        let own = serde_json::to_value(&settings.games[&game(follower)]).unwrap();
        assert_eq!(own, global, "{follower}: what differed, clutch and the bookmark dropped");
    }
    // An entry's missing fields took the shipped values in version 2, not the global ones.
    let cs2 = serde_json::to_value(&settings.games[&game("cs2")]).unwrap();
    let own = serde_json::json!({
        "events": { "multi_kill": { "tiers": [3, 4, 5], "least": 3 } },
        "cooldown": 300_000_000
    });
    assert_eq!(cs2, own, "its tiers, the least kills they stood for, its pause");
    let mine = serde_json::to_value(&settings.games[&game("my-game")]).unwrap();
    assert_eq!(mine, serde_json::json!({ "fight_span": 600_000_000 }), "whatever its id");

    let saved = serde_json::to_value(&settings).unwrap();
    for gone in ["rules", "multi_kill", "fight_kills", "fight_span", "watch", "cooldown"] {
        assert_eq!(saved.get(gone), None, "{gone} leaves the file");
    }
    assert_eq!(load(&saved.to_string()), settings, "version 3's shape loads as saved");
}

/// A file of version 3 is no older file: its entries load as they are and no other game gets
/// one. An entry that holds a full rule set beside version 3's events (mixed by hand) takes
/// the step and keeps those events over it.
#[test]
fn a_version_3_file_loads_as_it_is_and_a_mixed_entry_keeps_its_events() {
    let file = r#"{"games":{"cs2":{"events":{"death":{"enabled":true}},"watch":0}}}"#;
    let settings = load(file);
    assert_eq!(settings.games.len(), 1, "no game followed a global level");
    let table = settings.rules_for(&game("cs2"), ROUNDS);
    assert!(target(&table, "death").enabled);
    assert_eq!(table.watch, secs(0));

    let mixed = r#"{"games":{"my-game":{
        "events":{"death":{"enabled":true}},
        "rules":{"kill":{"enabled":true,"pre_roll":100000000,"post_roll":30000000}},
        "multi_kill":[2,3,4,5],"fight_kills":2}}}"#;
    let settings = load(mixed);
    let own = &settings.games[&game("my-game")].events;
    assert_eq!(own["death"].enabled, Some(true), "version 3's choice");
    assert_eq!(own["kill"].enabled, Some(true), "the rule set's");
    assert_eq!(settings.games.len(), 1, "no global level: the seven follow what ships");
}

/// `v2`'s module doc, Version 1: the minimum of kills becomes the tiers and the least kills of
/// a fight, and only a minimum of one keeps the kill targets.
#[test]
fn a_version_1_minimum_of_kills_becomes_the_tiers_that_clip_the_same_fights() {
    let rows: [(&str, bool, bool, &[u32], u32); 4] = [
        (r#"{"min_kills":3}"#, false, true, &[3, 4, 5], 3),
        (
            r#"{"min_kills":2,"rules":{"kill":{"enabled":true,"pre_roll":1,"post_roll":2}}}"#,
            false,
            true,
            &[2, 3, 4, 5],
            2,
        ),
        (r#"{"min_kills":1}"#, true, true, &[2, 3, 4, 5], 2),
        (
            r#"{"min_kills":9,"rules":{"clutch":{"enabled":true,"pre_roll":1,"post_roll":2}}}"#,
            false,
            false,
            &[5],
            5,
        ),
    ];
    for (json, kill, multi, tiers, least) in rows {
        let table = load(json).rules_for(&game("cs2"), ROUNDS);
        assert_eq!(target(&table, "kill").enabled, kill, "{json}");
        assert_eq!(target(&table, "multi_kill").enabled, multi, "{json}");
        assert_eq!(streak(&table).tiers(), tiers, "{json}");
        assert_eq!(streak(&table).least, least, "{json}");
    }
}

/// `v2`'s module doc, Tiers alone: a file written before the least kills of a fight keeps the
/// fights each rule set clipped, in a game that followed the global rules (CS2 here) and in
/// one with an entry. `exact` says whether the least kills make exactly the same fights.
#[test]
fn tiers_alone_become_the_least_kills_that_keep_every_fight_they_clipped() {
    let rows: [(&[u32], u32, bool, bool); 6] = [
        (&[2, 3, 4, 5], 2, true, true),
        (&[3, 4, 5], 3, true, true),
        (&[4, 5], 4, true, true),
        (&[5], 5, true, true),
        // A gap above the lowest tier: every fight it clipped still clips, and those above too.
        (&[2, 3], 2, true, false),
        // No tier: no fight was a multi-kill, so the target goes off.
        (&[], 2, false, true),
    ];
    for (tiers, least, on, exact) in rows {
        let json = format!(
            r#"{{"multi_kill":{tiers:?},"games":{{"the-finals":{{"multi_kill":{tiers:?}}}}}}}"#
        );
        let settings = load(&json);
        for id in ["cs2", "the-finals"] {
            let table = settings.rules_for(&game(id), ROUNDS);
            let multi = streak(&table);
            assert_eq!(multi.least, least, "{json}: {id}");
            assert_eq!(multi.tiers(), tiers, "{json}: {id}: the tiers stay for rounds");
            assert_eq!(target(&table, "multi_kill").enabled, on, "{json}: {id}");
            for kills in 1..=8 {
                let before = tiers_matched(tiers, kills);
                let after = on && multi.is_met(kills, false);
                assert!(!before || after, "{json}: a fight of {kills} kills still clips");
                assert!(!exact || before == after, "{json}: {kills} kills as before");
                assert_eq!(multi.is_met(kills, true), before, "{json}: rounds go by the tiers");
            }
        }
    }
}

/// A file that stores the least kills keeps them whatever its tiers, and a hand-edited count
/// outside the range is clamped by `normalized`.
#[test]
fn stored_least_kills_stay_and_are_clamped_into_their_range() {
    let json = r#"{"multi_kill":[2,3],"fight_kills":7,
                   "games":{"battlefield-6":{"fight_kills":99},"cs2":{"fight_kills":0}}}"#;
    let settings = load(json).normalized(|_| secs(120));
    let least = |id: &str| streak(&settings.rules_for(&game(id), FIGHTS)).least;
    assert_eq!(least("dota-2"), 7, "a game that followed the global rules");
    assert_eq!(least("battlefield-6"), LEAST_COUNT.1);
    assert_eq!(least("cs2"), LEAST_COUNT.0);
    let saved = serde_json::to_string(&settings).unwrap();
    assert!(saved.contains(r#""least":7"#), "{saved}");
    assert_eq!(load(&saved), settings, "version 3's shape loads as saved");
}

/// The old switches per game become that game's own copy of the global values, and every
/// game that followed the global values keeps them.
#[test]
fn version_1_game_switches_become_per_game_copies_of_the_global_values() {
    let old = r#"{"fight_span":600000000,"cooldown":100000000,"min_kills":3,
                  "game_events":{"cs2":{"death":true,"multi_kill":false},"the-finals":{}}}"#;
    let settings = load(old);
    let table = |id: &str| settings.rules_for(&game(id), ROUNDS);
    let own = table("cs2");
    assert!(target(&own, "death").enabled, "its switch");
    assert!(target(&own, "multi_kill").enabled, "its kill targets made fights of three");
    assert_eq!((own.fight_span, own.cooldown), (secs(60), secs(10)), "the global values");
    assert_eq!(streak(&own).tiers(), [3, 4, 5]);
    assert_eq!(table("the-finals"), table("dota-2"), "an empty entry: a plain copy");
    assert!(!target(&table("dota-2"), "death").enabled, "no switches: the global values");
    assert_eq!(table("dota-2").cooldown, secs(10));
    let saved = serde_json::to_string(&settings).unwrap();
    for gone in ["min_kills", "game_events"] {
        assert!(!saved.contains(gone), "{gone} leaves the file: {saved}");
    }
    assert_eq!(load(&saved), settings, "version 3's shape loads as saved");
}

/// `v2`'s module doc, Targets added later: a file from before the One-tap target
/// gets no choice for it, in a game that followed the global rules and in one with an entry,
/// so the kind's own values hold; a file that has the rule keeps it.
#[test]
fn a_file_from_before_the_one_tap_target_gets_no_choice_for_it() {
    let before = r#"{"multi_kill":[2,3,4,5],
                     "rules":{"headshot":{"enabled":true,"pre_roll":1,"post_roll":2}},
                     "games":{"cs2":{"rules":{
                         "kill":{"enabled":true,"pre_roll":1,"post_roll":2}}}}}"#;
    let settings = load(before);
    for id in ["cs2", "dota-2"] {
        assert!(!settings.games[&game(id)].events.contains_key("one_tap"), "{id}");
    }
    let followed = settings.rules_for(&game("dota-2"), ROUNDS);
    assert!(target(&followed, "headshot").enabled, "the file's own rules stay");
    let own = r#"{"multi_kill":[2],
                  "rules":{"one_tap":{"enabled":true,"pre_roll":40000000,"post_roll":10000000}}}"#;
    let table = load(own).rules_for(&game("cs2"), ROUNDS);
    let one_tap = target(&table, "one_tap");
    let stored = (one_tap.enabled, one_tap.pre_roll, one_tap.post_roll);
    assert_eq!(stored, (true, secs(4), secs(1)), "a file's own one-tap rule");
    let version_1 = load(r#"{"min_kills":1}"#);
    assert!(!version_1.games[&game("cs2")].events.contains_key("one_tap"), "a version 1 file");
}

/// The shipped auto clips per day are 100 GB. A file keeps the limit it stores, the old
/// default of 20 GB too (no migration: it may be the user's choice), for the games that
/// followed the global value and in a game's own rules; a game without the field gets the
/// shipped one.
#[test]
fn the_shipped_auto_clips_per_day_are_100_gb_and_a_file_keeps_the_limit_it_stores() {
    let shipped = ByteSize::from_gib(100);
    assert_eq!(AutoClipSettings::default().daily_budget(&game("cs2")), shipped);
    assert_eq!(load(r#"{"multi_kill":[2,3,4,5]}"#).daily_budget(&game("cs2")), shipped);
    let stored = load(
        r#"{"multi_kill":[2,3,4,5],"daily_budget":21474836480,
            "games":{"cs2":{"daily_budget":21474836480},"dota-2":{"watch":0}}}"#,
    );
    let twenty = ByteSize::from_gib(20);
    assert_eq!(stored.daily_budget(&game("cs2")), twenty);
    assert_eq!(stored.daily_budget(&game("dota-2")), shipped, "an entry without the field");
    assert_eq!(stored.daily_budget(&game("the-finals")), twenty, "it followed the global one");
    assert_eq!(stored.rules_for(&game("the-finals"), FIGHTS).daily_budget, twenty);
}

/// The step's fixed table is what version 2 shipped with (`v2`, Fixed data): the kinds the
/// games' declarations are held to, and none for an id version 2 did not know.
#[test]
fn version_2s_shipped_targets_are_the_steps_fixed_table() {
    assert_eq!(version_2_target("kill"), Some(ClipDefault::new(false, 10, 3)));
    assert_eq!(version_2_target("multi_kill"), Some(ClipDefault::new(true, 12, 4)));
    assert_eq!(version_2_target("highscore"), Some(ClipDefault::new(true, 5, 6)));
    assert_eq!(version_2_target("bookmark"), Some(ClipDefault::new(false, 20, 5)));
    assert_eq!(version_2_target("objective"), None);
}
