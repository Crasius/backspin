//! Table tests of the games' event declarations (`bsp_model::event`, module `def`): one
//! test per rule over every game of [`GAMES`], each failure naming its game and its kind. A rule
//! is a function from a set of kinds to its faults, so one more test proves on made-up sets that
//! each rule finds what it is there for.

use std::collections::BTreeSet;

use bsp_detect::profile::Profile;
use bsp_integration::Game;
use bsp_model::event::{BOOKMARK, EventDef, Role, ValueWords};
use bsp_model::settings::version_2_target;

use super::GAMES;

/// Fails with every fault `rule` finds in a game's kinds, each named with its game.
fn hold_every_game_to(rule: fn(&[&'static EventDef]) -> Vec<String>) {
    let faults: Vec<String> = GAMES
        .iter()
        .flat_map(|game| rule(game.events).into_iter().map(move |fault| (game.id, fault)))
        .map(|(game, fault)| format!("{game}: {fault}"))
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

/// Rule: an id is 1 to 32 lower-case letters, digits or `_`, unique in its set, and never the
/// bookmark's.
fn id_faults(events: &[&'static EventDef]) -> Vec<String> {
    let mut faults = Vec::new();
    let mut seen = BTreeSet::new();
    for def in events {
        let id = def.id;
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        if !(1..=32).contains(&id.len()) || !id.chars().all(plain) {
            faults.push(format!("`{id}` is no id: 1 to 32 of a-z, 0-9 and _"));
        }
        if id == BOOKMARK.id {
            faults.push(format!("`{id}` is the base's kind"));
        }
        if !seen.insert(id) {
            faults.push(format!("`{id}` is declared twice"));
        }
    }
    faults
}

/// Rule: what a kind counts as and what a streak counts is a kind of the same set, a streak
/// counts moments, and no chain of `counts_as` returns to its start.
fn link_faults(events: &[&'static EventDef]) -> Vec<String> {
    let mut faults = Vec::new();
    let find = |id: &str| events.iter().copied().find(|def| def.id == id);
    for def in events {
        let id = def.id;
        if let Some(target) = def.counts_as.filter(|target| find(target).is_none()) {
            faults.push(format!("`{id}` counts as `{target}`, which is not declared"));
        }
        if let Role::Streak { of, .. } = def.role {
            match find(of) {
                None => faults.push(format!("`{id}` is a streak of `{of}`, which is not declared")),
                Some(counted) if counted.role != Role::Moment => {
                    faults.push(format!("`{id}` is a streak of `{of}`, which is no moment"));
                }
                Some(_) => {}
            }
        }
        let mut chain = vec![id];
        for ancestor in def.ancestors(events) {
            if chain.contains(&ancestor.id) {
                faults.push(format!("`{id}` counts as itself by way of `{}`", chain.join("`, `")));
                break;
            }
            chain.push(ancestor.id);
        }
    }
    faults
}

/// Rule: a streak's tiers ascend and start at 2 or above, and each tier, like every count of a
/// streak, has words: the kind says how its value reads.
fn tier_faults(events: &[&'static EventDef]) -> Vec<String> {
    let mut faults = Vec::new();
    for def in events {
        let Role::Streak { tiers, .. } = def.role else { continue };
        let id = def.id;
        if tiers.first().is_some_and(|first| *first < 2) {
            faults.push(format!("`{id}`: its first tier is below 2"));
        }
        if !tiers.is_sorted_by(|low, high| low < high) {
            faults.push(format!("`{id}`: its tiers {tiers:?} do not ascend"));
        }
        let Some(words) = def.value else {
            faults.push(format!("`{id}` is a streak without words for its count"));
            continue;
        };
        for tier in tiers.iter().filter(|tier| words.label(**tier).trim().is_empty()) {
            faults.push(format!("`{id}`: tier {tier} has no label"));
        }
    }
    faults
}

#[test]
fn every_id_is_well_formed_unique_in_its_game_and_not_the_bookmarks() {
    hold_every_game_to(id_faults);
    assert_eq!(BOOKMARK.id, "bookmark");
}

#[test]
fn what_a_kind_counts_as_or_counts_is_a_kind_of_its_game_and_no_chain_returns() {
    hold_every_game_to(link_faults);
}

#[test]
fn a_streaks_tiers_ascend_from_two_and_each_has_a_label() {
    hold_every_game_to(tier_faults);
}

/// The rules find what they are there for, on made-up sets: each set breaks one rule, in the
/// kind the fault names.
#[test]
fn each_rule_finds_its_fault_in_a_made_up_set() {
    const fn kind(id: &'static str, counts_as: Option<&'static str>, role: Role) -> EventDef {
        EventDef { id, counts_as, role, ..BOOKMARK }
    }
    const fn streak(tiers: &'static [u32], value: Option<ValueWords>) -> EventDef {
        EventDef { value, ..kind("streak", None, Role::Streak { of: "kill", tiers }) }
    }
    const NAMELESS: ValueWords = ValueWords { pattern: " ", named: &[(3, "Triple")] };
    static KILL: EventDef = kind("kill", None, Role::Moment);
    static KILL_AGAIN: EventDef = kind("kill", None, Role::Moment);
    static UPPER: EventDef = kind("Kill", None, Role::Moment);
    static LONG: EventDef = kind("a_kind_whose_id_has_more_than_32_", None, Role::Moment);
    static OWN_BOOKMARK: EventDef = kind("bookmark", None, Role::Moment);
    static RING_A: EventDef = kind("ring_a", Some("ring_b"), Role::Moment);
    static RING_B: EventDef = kind("ring_b", Some("ring_c"), Role::Moment);
    static RING_C: EventDef = kind("ring_c", Some("ring_a"), Role::Moment);
    static SELF: EventDef = kind("selfish", Some("selfish"), Role::Moment);
    static DANGLING: EventDef = kind("headshot", Some("kill"), Role::Moment);
    static OF_NOTHING: EventDef = kind("streak", None, Role::Streak { of: "kill", tiers: &[] });
    static OF_A_STREAK: EventDef = kind("more", None, Role::Streak { of: "streak", tiers: &[] });
    static FROM_ONE: EventDef = streak(&[1, 2], Some(NAMELESS));
    static DESCENDING: EventDef = streak(&[3, 3, 2], Some(NAMELESS));
    static WORDLESS: EventDef = streak(&[2], None);
    static UNLABELLED: EventDef = streak(&[3, 4], Some(NAMELESS));

    type Rule = fn(&[&'static EventDef]) -> Vec<String>;
    let cases: [(Rule, &[&'static EventDef], &str); 13] = [
        (id_faults, &[&KILL, &KILL_AGAIN], "`kill` is declared twice"),
        (id_faults, &[&UPPER], "`Kill` is no id"),
        (id_faults, &[&LONG], "`a_kind_whose_id_has_more_than_32_` is no id"),
        (id_faults, &[&OWN_BOOKMARK], "`bookmark` is the base's kind"),
        (link_faults, &[&RING_A, &RING_B, &RING_C], "`ring_a` counts as itself"),
        (link_faults, &[&SELF], "`selfish` counts as itself"),
        (link_faults, &[&DANGLING], "`headshot` counts as `kill`, which is not declared"),
        (link_faults, &[&OF_NOTHING], "`streak` is a streak of `kill`, which is not declared"),
        (link_faults, &[&OF_NOTHING, &OF_A_STREAK], "`more` is a streak of `streak`, which is no"),
        (tier_faults, &[&KILL, &FROM_ONE], "`streak`: its first tier is below 2"),
        (tier_faults, &[&KILL, &DESCENDING], "`streak`: its tiers [3, 3, 2] do not ascend"),
        (tier_faults, &[&KILL, &WORDLESS], "`streak` is a streak without words"),
        (tier_faults, &[&KILL, &UNLABELLED], "`streak`: tier 4 has no label"),
    ];
    for (rule, events, fault) in cases {
        let found = rule(events);
        assert!(found.iter().any(|found| found.starts_with(fault)), "{fault}: {found:?}");
    }
    let sound: &[&'static EventDef] = &[&KILL, &DANGLING, &UNLABELLED];
    for rule in [id_faults, link_faults] {
        assert_eq!(rule(sound), [""; 0], "a sound set has no fault");
    }
}

/// The ids a game's data names: its stats files' highscore and every HUD language's banner
/// actions, kill marker, emblem ring, feed marks and evaluated kinds. A push or poll tracker
/// names its kinds in code, so nothing lists them here.
fn named_by_data(game: &Game) -> BTreeSet<String> {
    let mut named: BTreeSet<String> =
        game.stats.iter().map(|stats| stats.highscore.id.to_owned()).collect();
    for language in game.hud.iter().flat_map(|hud| hud.languages) {
        let what = format!("{} hud/{}", game.id, language.code);
        let profile = Profile::for_game(game, Some(language.code)).expect(&what);
        let actions = profile.banner().into_iter().flat_map(|banner| &banner.actions);
        named.extend(actions.map(|action| action.event.id().to_owned()));
        named.extend(profile.marker().map(|marker| marker.event.id().to_owned()));
        named.extend(profile.ring().map(|ring| ring.event.id().to_owned()));
        let marks = profile.feed().into_iter().flat_map(|feed| feed.marks.into_iter().flatten());
        named.extend(marks.map(|mark| mark.event.id().to_owned()));
        let evaluation = profile.manifest().evaluation.as_ref();
        named.extend(evaluation.into_iter().flat_map(|e| &e.kinds).map(|score| score.kind.clone()));
    }
    named
}

/// A game declares what its data names: every kind a stats source or a shipped HUD profile of
/// it names is declared, and a game that has only those sources declares no other moment. A
/// streak may be declared alone, for a game whose sources send no count (THE FINALS,
/// Battlefield 6). The kind a stats source names is the game's own definition, not one of the
/// same id. A push or poll tracker and a match report's parser name their kinds in code, so
/// their game's moments are not held to a list here.
#[test]
fn a_game_declares_the_kinds_its_data_names_and_without_a_tracker_no_other_moment() {
    for game in GAMES {
        let named = named_by_data(game);
        for id in &named {
            assert!(game.event(id).is_some(), "{}: its data names `{id}`, undeclared", game.id);
        }
        let tracked = game.gsi.is_some() || game.poll.is_some() || game.report.is_some();
        let moments = game.events.iter().filter(|def| def.role == Role::Moment);
        for def in moments.filter(|_| !tracked) {
            assert!(named.contains(def.id), "{}: no source names `{}`", game.id, def.id);
        }
        if let Some(stats) = &game.stats {
            let declared = game.event(stats.highscore.id);
            let own = declared.is_some_and(|def| std::ptr::eq(def, stats.highscore));
            assert!(own, "{}: its highscore is not one of its kinds", game.id);
        }
        assert_eq!(game.events.is_empty(), game.sources().is_empty(), "{}", game.id);
    }
}

/// A shipped profile's kinds are its game's own definitions: the loader resolves each id a
/// profile names against the game's declarations, so a banner's event, the kill marker's, the
/// emblem ring's and a feed mark's carry the constants the game declares.
#[test]
fn a_shipped_profiles_kinds_are_its_games_own_definitions() {
    for game in GAMES {
        for language in game.hud.iter().flat_map(|hud| hud.languages) {
            let what = format!("{} hud/{}", game.id, language.code);
            let profile = Profile::for_game(game, Some(language.code)).expect(&what);
            let actions = profile.banner().into_iter().flat_map(|banner| &banner.actions);
            let marker = profile.marker().map(|marker| marker.event);
            let ring = profile.ring().map(|ring| ring.event);
            let marks =
                profile.feed().into_iter().flat_map(|feed| feed.marks.into_iter().flatten());
            let named = actions.map(|action| action.event).chain(marker).chain(ring);
            for kind in named.chain(marks.map(|mark| mark.event)) {
                let own = game.event(kind.id()).is_some_and(|def| std::ptr::eq(def, kind.def()));
                assert!(own, "{what}: `{}` is not the game's own kind", kind.id());
            }
        }
    }
}

/// The seven games version 2 shipped with sources (`bsp_model::settings::auto_clips`, module
/// `file`, `V2_GAMES`): the only ones the step to version 3 gives version 2's rules.
const VERSION_2_GAMES: [&str; 7] =
    ["aimlab", "battlefield-6", "cs2", "dota-2", "kovaaks", "league-of-legends", "the-finals"];

/// A kind of a game version 2 shipped with sources ships with the values the rule of the same
/// id shipped with in settings version 2 (`version_2_target`: the fixed table of the step to
/// version 3), so a game that follows its declarations clips as it did under that rule set and
/// the step changes no rule. A kind version 2 did not know, and every kind of a game that came
/// later (Overwatch), brings its own values. The bookmark has no
/// target and so no shipped values.
#[test]
fn a_kinds_shipped_clip_values_are_version_2s_shipped_rule_of_its_id() {
    let games = GAMES.iter().filter(|game| VERSION_2_GAMES.contains(&game.id));
    let games = games.flat_map(|game| game.events.iter().map(|def| (game.id, *def)));
    for (game, def) in games {
        let Some(shipped) = version_2_target(def.id) else { continue };
        assert_eq!(def.clip, shipped, "{game}: `{}`", def.id);
    }
}
