//! Must-tests of CS2 GSI parsing and event derivation (rule `testing`, parsers of external data)
//! on the fixtures in `tests/fixtures/` (see the README there: written from the documented
//! format).

use std::path::PathBuf;

use bsp_integration::GsiTracker;
use bsp_model::clip::FacetKind;
use bsp_model::event::{Confidence, Event, EventKind, EventSource};
use bsp_model::settings::IntegrationSettings;
use bsp_model::time::{TimeSpan, Timestamp};
use game_cs2::{Cs2Payload, Cs2Tracker, GAME, MapPhase, RoundPhase, Team, events};

const KILL: EventKind = EventKind::of(&events::KILL);
const HEADSHOT: EventKind = EventKind::of(&events::HEADSHOT);
const ONE_TAP: EventKind = EventKind::of(&events::ONE_TAP);
const DEATH: EventKind = EventKind::of(&events::DEATH);
const ROUND_WIN: EventKind = EventKind::of(&events::ROUND_WIN);
const MATCH_WIN: EventKind = EventKind::of(&events::MATCH_WIN);

/// The kind of `event`, held to what the game declares: the event carries the game's
/// own definition, and nothing rides on it, no value and no lead.
fn kind_of(event: Event) -> EventKind {
    let id = event.kind.id();
    let own = GAME.event(id).is_some_and(|def| std::ptr::eq(def, event.kind.def()));
    assert!(own, "`{id}` is not one of the game's own kinds");
    assert_eq!((event.value, event.lead), (0, TimeSpan::ZERO), "`{id}`");
    event.kind
}

fn fixture(name: &str) -> PathBuf {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    PathBuf::from(root).join("tests").join("fixtures").join(name)
}

fn load(name: &str) -> Cs2Payload {
    let bytes = std::fs::read(fixture(name)).expect("the fixture exists");
    serde_json::from_slice(&bytes).expect("the fixture is a valid payload")
}

/// Feeds the fixtures one second apart and returns the event kinds of each.
fn kinds(names: &[&str]) -> Vec<Vec<EventKind>> {
    let mut tracker = Cs2Tracker::new();
    let mut now = Timestamp::from_hns(0);
    names
        .iter()
        .map(|name| {
            now = now + TimeSpan::from_secs(1);
            tracker.feed(&load(name), now).map(kind_of).collect()
        })
        .collect()
}

/// One kill is one event, a headshot of the kind `headshot` and never a `kill` beside it, and
/// the round's count is no event.
#[test]
fn kills_and_headshots_follow_round_kills_one_event_each() {
    let steps = kinds(&[
        "live_freezetime.json",
        "live_kill.json",
        "live_double_kill_headshot.json",
        "live_four_kills.json",
    ]);
    assert_eq!(steps[0], []);
    assert_eq!(steps[1], [KILL]);
    assert_eq!(steps[2], [HEADSHOT], "the round's second kill");
    assert_eq!(steps[3], [HEADSHOT, KILL], "its third and fourth");
}

#[test]
fn warm_up_kills_never_count() {
    let steps = kinds(&["warmup_kill.json", "live_freezetime.json", "live_kill.json"]);
    assert_eq!(steps, [vec![], vec![], vec![KILL]]);
}

#[test]
fn a_death_is_health_dropping_to_zero() {
    let steps =
        kinds(&["live_freezetime.json", "live_double_kill_headshot.json", "live_death.json"]);
    assert_eq!(steps[2], [DEATH]);
}

#[test]
fn kills_of_watched_players_and_bots_are_not_the_owners() {
    let steps = kinds(&[
        "live_freezetime.json",
        "live_kill.json",
        "live_double_kill_headshot.json",
        "live_death.json",
        "spectating_teammate.json",
        "spectating_bot.json",
        // The next round: the player is back with no kills, then gets one.
        "live_freezetime.json",
        "live_kill.json",
    ]);
    assert_eq!(steps[4..7], [[]; 3]);
    assert_eq!(steps[7], [KILL]);
}

#[test]
fn a_round_won_while_dead_counts_once_and_a_lost_round_not_at_all() {
    let steps = kinds(&[
        "live_freezetime.json",
        "spectating_teammate.json",
        "round_over_ct_win.json",
        "round_over_ct_win.json",
        "live_freezetime.json",
        "live_kill.json",
        "round_over_t_win.json",
    ]);
    assert_eq!(steps[2], [ROUND_WIN]);
    assert_eq!(steps[3], [], "one win per round");
    assert_eq!(steps[6], [], "the player is CT; T won");
}

#[test]
fn a_won_match_ends_with_the_last_kill_the_round_and_the_match() {
    let steps = kinds(&["live_freezetime.json", "gameover_ct_win.json", "gameover_ct_win.json"]);
    assert_eq!(steps[1], [HEADSHOT, HEADSHOT, ROUND_WIN, MATCH_WIN]);
    assert_eq!(steps[2], []);
}

#[test]
fn a_match_the_owner_only_watches_never_counts() {
    let steps = kinds(&["observer_other_match.json", "observer_other_match.json"]);
    assert_eq!(steps, [vec![], vec![]]);
}

#[test]
fn the_first_payload_and_one_after_the_menu_only_set_the_baseline() {
    let steps = kinds(&[
        "live_double_kill_headshot.json",
        "menu.json",
        "live_kill.json",
        "live_double_kill_headshot.json",
    ]);
    assert_eq!(steps[..3], [[]; 3]);
    assert_eq!(steps[3], [HEADSHOT]);
}

/// The match the tracker follows names its mode for the user's choices, and the default
/// choices make auto clips only where a round is a real round (module `mode`, Defaults); the
/// menu ends the match.
#[test]
fn the_match_names_its_mode_and_the_defaults_choose_the_real_rounds() {
    let game = GAME.game_id();
    let defaults = IntegrationSettings::default();
    let payload = |mode: &str, map: &str| -> Cs2Payload {
        let json = format!(
            r#"{{"provider":{{"steamid":"76561198000000001"}},
                 "map":{{"mode":"{mode}","name":"{map}","phase":"live"}}}}"#
        );
        serde_json::from_str(&json).unwrap()
    };
    let rows = [
        ("competitive", "de_mirage", "competitive", true),
        ("scrimcomp2v2", "de_vertigo", "wingman", true),
        ("casual", "de_dust2", "casual", false),
        ("deathmatch", "de_mirage", "deathmatch", false),
        ("gungameprogressive", "ar_shoots", "arms_race", false),
        ("retakes", "de_inferno", "retakes", false),
        ("custom", "my_map", "workshop", false),
        ("competitive", "workshop/1/aim", "workshop", false),
        ("a_later_mode", "de_nuke", "other", true),
    ];
    let at = Timestamp::from_hns(1);
    for (value, map, key, on) in rows {
        let mut tracker = Cs2Tracker::new();
        assert_eq!(tracker.current_match(), None, "no map yet");
        tracker.feed(&payload(value, map), at).for_each(drop);
        let seen = tracker.current_match().unwrap();
        assert_eq!((seen.mode.key, seen.mode_value, seen.map), (key, value, map));
        assert_eq!(defaults.auto_clips_in(&game, seen.mode), on, "{value} on {map}");
        assert_eq!(GAME.mode(key), Some(seen.mode), "one of the game's modes");
    }
    let mut tracker = Cs2Tracker::new();
    tracker.feed(&payload("deathmatch", "de_mirage"), at).for_each(drop);
    tracker.feed(&load("menu.json"), at).for_each(drop);
    assert_eq!(tracker.current_match(), None, "the menu");
}

/// A clip is filed under the mode's name on the settings page and the map as the game names it
/// (module `tracker`, Facets): from the match's first payload, warm-up included, until the menu.
#[test]
fn the_match_states_its_mode_and_map_as_facets_until_the_menu() {
    let at = Timestamp::from_hns(1);
    let facets =
        |tracker: &Cs2Tracker| FacetKind::ALL.map(|kind| tracker.facet(kind).map(str::to_owned));
    let stated = |mode: &str, map: &str| [Some(mode.to_owned()), Some(map.to_owned()), None];
    let mut tracker = Cs2Tracker::new();
    assert_eq!(facets(&tracker), [None, None, None], "no payload yet");
    tracker.feed(&load("warmup_kill.json"), at).for_each(drop);
    assert_eq!(facets(&tracker), stated("Competitive and Premier", "de_mirage"), "warm-up");
    tracker.feed(&load("live_kill.json"), at).for_each(drop);
    assert_eq!(facets(&tracker), stated("Competitive and Premier", "de_mirage"));
    tracker.feed(&load("menu.json"), at).for_each(drop);
    assert_eq!(facets(&tracker), [None, None, None], "the menu states no match");

    let payload = |mode: &str, map: &str| -> Cs2Payload {
        let json = format!(
            r#"{{"provider":{{"steamid":"76561198000000001"}},
                 "map":{{"mode":"{mode}","name":"{map}","phase":"live"}}}}"#
        );
        serde_json::from_str(&json).unwrap()
    };
    let rows = [
        ("scrimcomp2v2", "de_vertigo", Some("Wingman")),
        ("competitive", "workshop/1/aim", Some("Workshop maps")),
        ("a_later_mode", "de_nuke", Some("a_later_mode")),
        ("", "de_nuke", None),
    ];
    for (value, map, mode) in rows {
        let mut tracker = Cs2Tracker::new();
        tracker.feed(&payload(value, map), at).for_each(drop);
        let expected = [mode.map(str::to_owned), Some(map.to_owned()), None];
        assert_eq!(facets(&tracker), expected, "{value:?} on {map}");
    }
}

#[test]
fn events_carry_the_arrival_time_and_the_game_api_as_source() {
    let mut tracker = Cs2Tracker::new();
    let first = Timestamp::from_hns(0) + TimeSpan::from_secs(30);
    assert_eq!(tracker.feed(&load("live_freezetime.json"), first).count(), 0);
    let arrival = first + TimeSpan::from_millis(2_350);
    let events: Vec<_> = tracker.feed(&load("live_kill.json"), arrival).collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].time, arrival);
    assert_eq!(events[0].source, EventSource::GameApi);
    assert_eq!(events[0].confidence, Confidence::CERTAIN);
}

#[test]
fn unknown_blocks_and_values_of_newer_versions_parse() {
    let payload = load("unknown_fields.json");
    let map = payload.map.as_ref().unwrap();
    assert_eq!(map.phase, Some(MapPhase::Other));
    assert_eq!(payload.round.as_ref().unwrap().phase, Some(RoundPhase::Other));
    assert_eq!(payload.player.as_ref().unwrap().team, Some(Team::Other));
    let mut tracker = Cs2Tracker::new();
    assert_eq!(tracker.feed(&payload, Timestamp::from_hns(0)).count(), 0);
}

#[test]
fn a_payload_with_wrong_types_is_rejected() {
    let bytes = std::fs::read(fixture("malformed_types.json")).unwrap();
    assert!(serde_json::from_slice::<Cs2Payload>(&bytes).is_err());
}

/// One-taps (`game_cs2`, module `one_tap`): the player's live payload with
/// `kills` and `headshots` this round and `weapon` (name, type, state) in hand with `clip` bullets,
/// the way `player_weapons` reports it (fixture README, Weapons).
fn armed(
    kills: i64,
    headshots: i64,
    (name, kind, state): (&str, &str, &str),
    clip: i64,
) -> Cs2Payload {
    let kind = if kind.is_empty() { String::new() } else { format!(r#""type":"{kind}","#) };
    let ammo =
        if clip < 0 { String::new() } else { format!(r#""ammo_clip":{clip},"ammo_clip_max":30,"#) };
    let json = format!(
        r#"{{"provider":{{"steamid":"76561198000000001"}},
             "map":{{"mode":"competitive","name":"de_mirage","phase":"live"}},
             "round":{{"phase":"live"}},
             "player":{{"steamid":"76561198000000001","team":"CT",
               "state":{{"health":100,"round_kills":{kills},"round_killhs":{headshots}}},
               "weapons":{{"weapon_0":{{"name":"weapon_knife","type":"Knife","state":"holstered"}},
                 "weapon_1":{{"name":"{name}",{kind}{ammo}"state":"{state}"}}}}}}}}"#
    );
    serde_json::from_str(&json).expect("a valid payload")
}

const AK: (&str, &str, &str) = ("weapon_ak47", "Rifle", "active");

/// Feeds `steps` (milliseconds after the start, payload) and returns the kinds of each.
fn shots(steps: &[(i64, Cs2Payload)]) -> Vec<Vec<EventKind>> {
    let mut tracker = Cs2Tracker::new();
    let start = Timestamp::from_hns(0) + TimeSpan::from_secs(60);
    steps
        .iter()
        .map(|(ms, payload)| {
            tracker.feed(payload, start + TimeSpan::from_millis(*ms)).map(kind_of).collect()
        })
        .collect()
}

/// A one-tap is one event in place of its kill's headshot event:
/// the kill is never sent twice.
#[test]
fn a_single_bullet_headshot_after_a_pause_is_one_one_tap_event_and_no_headshot_beside_it() {
    let next = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_100, armed(1, 1, AK, 29)),
    ]);
    assert_eq!(next[2], [ONE_TAP], "the kill in the next payload");
    let same = shots(&[(0, armed(0, 0, AK, 30)), (1_000, armed(1, 1, AK, 29))]);
    assert_eq!(same[1], [ONE_TAP], "the bullet and its kill in one payload");
    let first = shots(&[(0, armed(0, 0, AK, 30)), (200, armed(1, 1, AK, 29))]);
    assert_eq!(first[1], [ONE_TAP], "no shot before it since the baseline");
    // One bullet, two kills in one payload: the one-tap stands for one of them only.
    let through = shots(&[(0, armed(0, 0, AK, 30)), (1_000, armed(2, 2, AK, 29))]);
    assert_eq!(through[1], [ONE_TAP, HEADSHOT], "two headshots, one of them the one-tap");
    let beside = shots(&[(0, armed(0, 0, AK, 30)), (1_000, armed(2, 1, AK, 29))]);
    assert_eq!(beside[1], [ONE_TAP, KILL], "a one-tap and a kill without a headshot");
    let late = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_300, armed(1, 1, AK, 29)),
    ]);
    assert_eq!(late[2], [HEADSHOT], "a kill 0.3 s after the bullet is another's");
}

#[test]
fn a_spray_a_body_shot_and_a_bursts_second_bullet_are_no_one_taps() {
    let spray = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 27)),
        (1_100, armed(1, 1, AK, 27)),
    ]);
    assert_eq!(spray[2], [HEADSHOT], "three bullets in one payload");
    let tapping = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_100, armed(0, 0, AK, 28)),
        (1_200, armed(1, 1, AK, 27)),
    ]);
    assert_eq!(tapping[3], [HEADSHOT], "single drops a payload apart are a spray too");
    let body = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_100, armed(1, 0, AK, 29)),
    ]);
    assert_eq!(body[2], [KILL]);
    let burst = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_150, armed(0, 0, AK, 28)),
        (1_250, armed(1, 1, AK, 28)),
    ]);
    assert_eq!(burst[3], [HEADSHOT], "the second bullet may have killed");
    let together = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_150, armed(1, 1, AK, 28)),
    ]);
    assert_eq!(together[2], [HEADSHOT], "the second bullet and the kill in one payload");
}

#[test]
fn a_knife_or_a_zeus_kill_is_no_one_tap() {
    let knife = ("weapon_knife_karambit", "Knife", "active");
    let stab = shots(&[(0, armed(0, 0, knife, -1)), (1_000, armed(1, 1, knife, -1))]);
    assert_eq!(stab[1], [HEADSHOT]);
    let zeus = ("weapon_taser", "", "active");
    let zap = shots(&[(0, armed(0, 0, zeus, 1)), (1_000, armed(1, 1, zeus, 0))]);
    assert_eq!(zap[1], [HEADSHOT], "the Zeus has no type and fires no bullet");
    let switched = shots(&[
        (0, armed(0, 0, AK, 30)),
        (1_000, armed(0, 0, AK, 29)),
        (1_050, armed(1, 1, knife, -1)),
    ]);
    assert_eq!(switched[2], [HEADSHOT], "another weapon in hand drops the candidate");
}

#[test]
fn a_reload_is_no_pause_by_itself() {
    let reloading = ("weapon_ak47", "Rifle", "reloading");
    let steps = |shot_ms| {
        shots(&[
            (0, armed(0, 0, AK, 30)),
            (1_000, armed(0, 0, AK, 25)),
            (1_100, armed(0, 0, reloading, 25)),
            (1_300, armed(0, 0, AK, 30)),
            (shot_ms, armed(1, 1, AK, 29)),
        ])
    };
    assert_eq!(steps(1_400)[4], [HEADSHOT], "0.4 s after the spray: no quiet");
    assert_eq!(steps(1_600)[4], [ONE_TAP], "0.6 s after it");
}

#[test]
fn the_fixture_one_tap_follows_its_ready_payload() {
    let steps = kinds(&["live_weapons_ready.json", "live_one_tap.json"]);
    assert_eq!(steps, [vec![], vec![ONE_TAP]]);
    let ready = load("live_weapons_ready.json");
    let player = ready.player.as_ref().unwrap();
    let (key, weapon) = player.weapon_in_hand().unwrap();
    assert_eq!(
        (key, weapon.name.as_deref(), weapon.ammo_clip),
        ("weapon_1", Some("weapon_deagle"), Some(7))
    );
    assert!(weapon.is_gun());
    let weapons = player.weapons.as_ref().unwrap();
    assert!(!weapons["weapon_2"].is_gun(), "the Zeus");
    assert!(!weapons["weapon_0"].is_gun() && !weapons["weapon_3"].is_gun(), "knife and grenade");
}
