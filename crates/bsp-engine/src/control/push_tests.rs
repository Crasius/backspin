//! Push events on the control thread (rule `testing`, engine level): payloads of an
//! installed push game save an auto clip with its markers when the session is that game's,
//! through the real control and disk paths (the harness of `detect_tests`); a CS2 payload's round
//! state reaches the trigger policy before its events, and only in a mode the user
//! allows; the clips and the recording of a CS2 match are filed under its mode and map
//! (`crate::clips::facets`). The payloads come as the listener's sink sends them, parsed by the game's own
//! integration from JSON (`GsiTrackerDef::parse`) and sent as `ControlMessage::Gsi` stamped on
//! arrival; no listener runs and no config file is written.

use std::collections::BTreeSet;

use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::EventSource;
use bsp_model::game::SourceState;
use bsp_testkit::Watchdog;

use super::detect_tests::{Harness, KILL, at, edit_rules, markers, moments, near, settings, shown};
use super::*;

const OWNER: &str = "76561198000000001";

/// `body` as a payload of the registered push game `id`, parsed as the listener parses it.
fn parsed(id: &str, body: &str) -> GsiPayload {
    let game = bsp_games::by_id(&GameId::new(id)).expect("a registered game");
    let gsi = game.gsi.as_ref().expect("a push game");
    gsi.tracker.parse(game.game_id(), body.as_bytes()).expect("the game's payload")
}

/// The player's Dota 2 payload with `kills`, in one match on Radiant.
fn dota(kills: i64) -> GsiPayload {
    parsed(
        "dota-2",
        &format!(
            r#"{{"provider":{{"appid":570}},
                "map":{{"matchid":"7000000001","win_team":"none"}},
                "player":{{"steamid":"{OWNER}","team_name":"radiant","kills":{kills},
                           "deaths":0,"assists":0}}}}"#
        ),
    )
}

/// The player's CS2 payload on CT in a live competitive match: the round in `phase`
/// (`freezetime`, `live`, `over`) with `kills` so far; a decided round was won by CT.
pub(super) fn cs2(phase: &str, kills: i64) -> GsiPayload {
    cs2_in("competitive", phase, kills)
}

/// [`cs2`] in a match whose `map.mode` is `mode`.
fn cs2_in(mode: &str, phase: &str, kills: i64) -> GsiPayload {
    cs2_on(mode, "de_mirage", phase, kills)
}

/// [`cs2_in`] on the map `map`.
fn cs2_on(mode: &str, map: &str, phase: &str, kills: i64) -> GsiPayload {
    let won = if phase == "over" { r#","win_team":"CT""# } else { "" };
    parsed(
        "cs2",
        &format!(
            r#"{{"provider":{{"appid":730,"steamid":"{OWNER}"}},
                "map":{{"mode":"{mode}","name":"{map}","phase":"live"}},
                "round":{{"phase":"{phase}"{won}}},
                "player":{{"steamid":"{OWNER}","team":"CT",
                           "state":{{"health":100,"round_kills":{kills},"round_killhs":0}}}}}}"#
        ),
    )
}

/// The player's CS2 payload in a live competitive round with `kills` and `headshots` so far and,
/// with `clip`, an AK-47 in hand with that many bullets (`game_cs2`, module `one_tap`).
fn cs2_shots(kills: i64, headshots: i64, clip: Option<i64>) -> GsiPayload {
    let weapons = clip.map_or_else(String::new, |clip| {
        format!(
            r#","weapons":{{"weapon_0":{{"name":"weapon_ak47","type":"Rifle","ammo_clip":{clip},
                 "ammo_clip_max":30,"state":"active"}}}}"#
        )
    });
    parsed(
        "cs2",
        &format!(
            r#"{{"provider":{{"appid":730,"steamid":"{OWNER}"}},
                "map":{{"mode":"competitive","name":"de_mirage","phase":"live"}},
                "round":{{"phase":"live"}},
                "player":{{"steamid":"{OWNER}","team":"CT",
                           "state":{{"health":100,"round_kills":{kills},
                                     "round_killhs":{headshots}}}{weapons}}}}}"#
        ),
    )
}

/// CS2's payload in the main menu: no map.
fn cs2_menu() -> GsiPayload {
    let body = format!(
        r#"{{"provider":{{"appid":730,"steamid":"{OWNER}"}},
            "player":{{"steamid":"{OWNER}","activity":"menu"}}}}"#
    );
    parsed("cs2", &body)
}

/// The facets of a CS2 match in `mode` on `map`, as a sidecar holds them.
fn filed(mode: &str, map: &str) -> Vec<Facet> {
    let facet = |kind, value: &str| Facet { kind, value: value.to_owned() };
    vec![facet(FacetKind::Mode, mode), facet(FacetKind::Map, map)]
}

/// The settings with the push integrations of `games` installed.
pub(super) fn installed(games: &[&str]) -> Settings {
    let mut settings = settings();
    settings.integrations.installed =
        games.iter().map(|id| GameId::new(id)).collect::<BTreeSet<_>>();
    settings
}

/// The listener received `payload` at `secs`.
pub(super) fn post(harness: &mut Harness, payload: GsiPayload, secs: i64) {
    harness.run_to(at(secs));
    harness.control.handle(ControlMessage::Gsi(Box::new(payload), at(secs)));
}

#[test]
fn two_kills_of_the_sessions_push_game_save_one_auto_clip_by_the_trigger_policy() {
    let _watchdog = Watchdog::new("push auto clips", Duration::from_secs(60));
    let mut harness = Harness::new("push", "dota-2", installed(&["dota-2"]));
    post(&mut harness, dota(0), 99);
    post(&mut harness, dota(1), 100);
    post(&mut harness, dota(2), 105);
    harness.run_to(at(200));
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    // The kills make a multi-kill and bring its 12 s before and 4 s after: 88 s to 109 s.
    assert!(near(clips[0].duration, TimeSpan::from_secs(21)), "{}", clips[0].duration);
    let (api, secs) = (EventSource::GameApi, TimeSpan::from_secs);
    assert_eq!(markers(&clips[0]), [(KILL, secs(12), api), (KILL, secs(17), api)]);
    assert_eq!((clips[0].kind, clips[0].game.as_str()), (ClipKind::Auto, "dota-2"));
    harness.end();
}

/// A CS2 round is one clip whatever the gaps, cut when the next round starts: two kills
/// 95 s apart, past the fight span and the watch, make one clip once the next freeze time comes;
/// a round with one kill makes none.
#[test]
fn a_cs2_round_is_one_auto_clip_cut_at_the_next_round_and_a_lone_kill_makes_none() {
    let _watchdog = Watchdog::new("push rounds", Duration::from_secs(60));
    let mut harness = Harness::new("rounds", "cs2", installed(&["cs2"]));
    post(&mut harness, cs2("freezetime", 0), 5);
    post(&mut harness, cs2("live", 0), 10);
    post(&mut harness, cs2("live", 1), 27);
    post(&mut harness, cs2("live", 2), 120);
    post(&mut harness, cs2("over", 2), 122);
    post(&mut harness, cs2("freezetime", 0), 128);
    // The replay buffer's limit would cut it at 130 s (15 s plus 115 s); the round did first.
    harness.run_to(at(129));
    let clips = harness.auto_clips(1);
    let (api, secs) = (EventSource::GameApi, TimeSpan::from_secs);
    // The multi-kill's 12 s before the first kill and 4 s after the last: 15 s to 124 s; the
    // round win is off, so only a marker.
    assert!(near(clips[0].duration, secs(109)), "{}", clips[0].duration);
    let expected = [(KILL, secs(12), api), (KILL, secs(105), api), ("round_win", secs(107), api)];
    assert_eq!(markers(&clips[0]), expected);
    assert_eq!(clips[0].facets, filed("Competitive and Premier", "de_mirage"));

    post(&mut harness, cs2("live", 0), 135);
    post(&mut harness, cs2("live", 1), 140);
    post(&mut harness, cs2("over", 1), 145);
    post(&mut harness, cs2("freezetime", 0), 150);
    harness.run_to(at(200));
    assert_eq!(harness.saved().len(), 1, "a lone kill makes no clip");
    let stats = harness.control.holder_run().policy.stats();
    assert_eq!((stats.requests, stats.round_ends, stats.no_target), (1, 2, 1));
    harness.end();
}

/// A clip is filed under the mode and the map of the match it shows (`crate::clips::facets`, A
/// clip's facets): a manual clip saved back in the menu still carries them, one that shows only
/// the menu carries none, and a mode the user keeps off for auto clips is named all the same.
#[test]
fn a_manual_clip_carries_the_mode_and_map_of_the_match_it_shows_also_from_the_menu() {
    let _watchdog = Watchdog::new("push facets", Duration::from_secs(60));
    let mut harness = Harness::new("facets", "cs2", installed(&["cs2"]));
    let half_minute = Some(TimeSpan::from_secs(30));
    post(&mut harness, cs2_menu(), 5);
    post(&mut harness, cs2_in("deathmatch", "live", 0), 10);
    post(&mut harness, cs2_in("deathmatch", "live", 1), 30);
    post(&mut harness, cs2_menu(), 40);
    // 30 s to 60 s: the match's last 10 s and the menu.
    harness.run_to(at(60));
    clips::save_manual(&mut harness.control, half_minute, at(60)).unwrap();
    // 70 s to 100 s: the menu alone.
    harness.run_to(at(100));
    clips::save_manual(&mut harness.control, half_minute, at(100)).unwrap();
    let manual = harness.clips(ClipKind::Manual, 2);
    assert_eq!(manual[0].facets, filed("Deathmatch", "de_mirage"), "saved from the menu");
    assert_eq!(manual[1].facets, [], "the menu states no match");
    assert!(harness.saved().is_empty(), "Deathmatch makes no auto clip by default");
    harness.end();
}

/// A recording is filed under the facets that hold when it starts and under every match that
/// begins while it runs; the menu after a match leaves it under that match, and the game's end
/// ends what its tracker stated (`crate::clips::facets`, A recording's facets). The harness
/// has no encoder, so the recording writes no file: its slot is read instead
/// (`recording::writer`'s tests write the file from the slot).
#[test]
fn a_recording_is_filed_under_the_match_at_its_start_and_each_later_one() {
    let _watchdog = Watchdog::new("push recording facets", Duration::from_secs(60));
    let mut harness = Harness::new("recording-facets", "cs2", installed(&["cs2"]));
    let slot = |harness: &Harness| {
        harness.control.recording.as_ref().map(|(_, recording)| recording.facets())
    };
    post(&mut harness, cs2_on("scrimcomp2v2", "de_vertigo", "live", 0), 10);
    effects::apply_input(&mut harness.control, 0, Input::ToggleRecording { at: at(10) }, "test")
        .unwrap();
    assert_eq!(slot(&harness), Some(filed("Wingman", "de_vertigo")), "the match at its start");
    let now = at(10);
    harness.control.handle(ControlMessage::Gsi(Box::new(cs2_menu()), now));
    assert_eq!(slot(&harness), Some(filed("Wingman", "de_vertigo")), "the menu changes nothing");
    harness.control.handle(ControlMessage::Gsi(Box::new(cs2_in("casual", "live", 0)), now));
    assert_eq!(slot(&harness), Some(filed("Casual", "de_mirage")), "the next match");

    // The game closes in the match: its tracker hears no menu, and the log ends the stretch.
    effects::end_runs(&mut harness.control);
    let game = GameId::new("cs2");
    assert_eq!(harness.control.facets.within(&game, at(5), at(10)), filed("Casual", "de_mirage"));
    assert_eq!(harness.control.facets.within(&game, at(11), at(60)), [], "after the game went");
    harness.end();
}

/// The user's per-mode choice: a Deathmatch round with two kills makes no clip and leaves no
/// event behind with the default settings, and makes its clip once Deathmatch is on.
#[test]
fn a_cs2_round_in_a_mode_the_owner_keeps_off_makes_no_clip_and_stores_no_event() {
    let _watchdog = Watchdog::new("push modes", Duration::from_secs(60));
    let mut deathmatch_on = installed(&["cs2"]);
    let cs2 = bsp_games::by_id(&GameId::new("cs2")).expect("CS2 is registered");
    let deathmatch = cs2.mode("deathmatch").expect("a CS2 mode");
    deathmatch_on.integrations.set_auto_clips_in(&cs2.game_id(), deathmatch, true);
    for (name, settings, clips) in
        [("mode-off", installed(&["cs2"]), 0), ("mode-on", deathmatch_on, 1)]
    {
        let mut harness = Harness::new(name, "cs2", settings);
        post(&mut harness, cs2_in("deathmatch", "live", 0), 10);
        post(&mut harness, cs2_in("deathmatch", "live", 1), 20);
        post(&mut harness, cs2_in("deathmatch", "live", 2), 25);
        post(&mut harness, cs2_in("deathmatch", "over", 2), 30);
        post(&mut harness, cs2_in("deathmatch", "freezetime", 0), 35);
        harness.run_to(at(37));
        let lists = harness.integration_lists();
        let cs2 = lists.last().and_then(|list| list.iter().find(|e| e.game.as_str() == "cs2"));
        let shown = cs2.and_then(|entry| entry.sources.first()).map(|s| s.state.clone());
        let off =
            SourceState::ModeOff { mode: "deathmatch".to_owned(), map: "de_mirage".to_owned() };
        let expected = if clips == 0 { off } else { SourceState::Receiving };
        assert_eq!(shown, Some(expected), "{name}: the status names the mode");
        harness.run_to(at(120));
        let recent = harness.control.holder_run().events.within(at(0), at(150)).count();
        let stats = harness.control.holder_run().policy.stats();
        if clips == 0 {
            assert!(harness.saved().is_empty(), "{name}");
            assert_eq!((recent, stats.requests, stats.round_ends), (0, 0, 0), "nothing stored");
        } else {
            assert_eq!(harness.auto_clips(clips).len(), clips, "{name}");
            assert_eq!((recent, stats.requests), (3, 1), "{name}: two kills and the round");
        }
        harness.end();
    }
}

/// One game moment is one marker: a CS2 kill, headshot kill and
/// one-tap, and a Dota 2 kill, each as its game's tracker sends it, leave exactly one marker,
/// of the moment's own kind, in a clip that shows them.
#[test]
fn each_push_moment_is_exactly_one_marker() {
    let _watchdog = Watchdog::new("push moments", Duration::from_secs(60));
    let cases = [
        ("cs2-kill", "cs2", [cs2_shots(0, 0, None), cs2_shots(1, 0, None)], KILL),
        ("cs2-headshot", "cs2", [cs2_shots(0, 0, None), cs2_shots(1, 1, None)], "headshot"),
        ("cs2-one-tap", "cs2", [cs2_shots(0, 0, Some(30)), cs2_shots(1, 1, Some(29))], "one_tap"),
        ("dota-2-kill", "dota-2", [dota(0), dota(1)], KILL),
    ];
    for (name, game, payloads, id) in cases {
        let mut harness = Harness::new(name, game, installed(&[game]));
        for (secs, payload) in (10..).zip(payloads) {
            post(&mut harness, payload, secs);
        }
        let sidecar = shown(&mut harness, 30);
        assert_eq!(moments(&sidecar), [id], "{name}");
        assert_eq!(sidecar.markers.len(), 1, "{name}: {:?}", sidecar.markers);
        harness.end();
    }
}

/// A streak is counted, never stored: five kills of
/// one CS2 round and of one Dota 2 fight store five kill markers and no count, and each clip is
/// titled as the streak, Ace.
#[test]
fn a_burst_of_pushed_kills_stores_one_marker_each_and_is_titled_as_the_streak() {
    let _watchdog = Watchdog::new("push burst", Duration::from_secs(60));
    let cs2_round: Vec<(GsiPayload, i64)> = (0..=5)
        .map(|kills| (cs2("live", kills), 10 + kills))
        .chain([(cs2("over", 5), 20), (cs2("freezetime", 0), 26)])
        .collect();
    let dota_fight: Vec<(GsiPayload, i64)> =
        (0..=5).map(|kills| (dota(kills), 10 + kills)).collect();
    for (game, script) in [("cs2", cs2_round), ("dota-2", dota_fight)] {
        let mut harness = Harness::new(&format!("burst-{game}"), game, installed(&[game]));
        for (payload, secs) in script {
            post(&mut harness, payload, secs);
        }
        harness.run_to(at(200));
        let clips = harness.auto_clips(1);
        assert_eq!(moments(&clips[0]), [KILL; 5], "{game}");
        let kinds: Vec<&str> = clips[0].markers.iter().map(|m| m.kind.as_str()).collect();
        assert!(!kinds.contains(&"multi_kill"), "{game}: no count is stored: {kinds:?}");
        assert_eq!(clips[0].event_title().as_deref(), Some("Ace"), "{game}");
        harness.end();
    }
}

/// A streak is named only for the moments of one round (`bsp_model::clip::title`, A streak's
/// named value). Regression: a manual clip that holds three kills of one CS2 round and two of
/// the next was titled "Ace", the streak's name for five; it reads "5 kills".
#[test]
fn a_manual_clip_over_two_cs2_rounds_of_five_kills_is_not_titled_as_a_streak() {
    let _watchdog = Watchdog::new("push manual streak", Duration::from_secs(60));
    let mut harness = Harness::new("manual-streak", "cs2", installed(&["cs2"]));
    let rounds = [
        ("freezetime", 0, 5),
        ("live", 0, 10),
        ("live", 1, 11),
        ("live", 2, 12),
        ("live", 3, 13),
        ("over", 3, 15),
        ("freezetime", 0, 20),
        ("live", 0, 25),
        ("live", 1, 26),
        ("live", 2, 27),
        ("over", 2, 30),
        ("freezetime", 0, 35),
    ];
    for (phase, kills, secs) in rounds {
        post(&mut harness, cs2(phase, kills), secs);
    }
    harness.run_to(at(60));
    clips::save_manual(&mut harness.control, Some(TimeSpan::from_secs(58)), at(60)).unwrap();
    let manual = harness.clips(ClipKind::Manual, 1);
    let kills = moments(&manual[0]).into_iter().filter(|id| *id == KILL).count();
    assert_eq!(kills, 5, "{:?}", moments(&manual[0]));
    assert_eq!(manual[0].event_title().as_deref(), Some("5 kills, 2 round wins"));
    harness.end();
}

/// Change 2 of the game-events work: a one-tap is one event, so with One-tap and
/// Headshot both on and different seconds its clip takes the One-tap row's, not the wider of
/// the two.
#[test]
fn a_cs2_one_taps_window_is_the_one_tap_rows() {
    let _watchdog = Watchdog::new("one-tap window", Duration::from_secs(60));
    let mut both = installed(&["cs2"]);
    edit_rules(&mut both, "cs2", |rules| {
        let one_tap = rules.target_mut("one_tap").expect("CS2 declares one-taps");
        (one_tap.enabled, one_tap.pre_roll, one_tap.post_roll) =
            (true, TimeSpan::from_secs(7), TimeSpan::from_secs(2));
        let headshot = rules.target_mut("headshot").expect("CS2 declares headshots");
        (headshot.enabled, headshot.pre_roll, headshot.post_roll) =
            (true, TimeSpan::from_secs(15), TimeSpan::from_secs(5));
    });
    let mut harness = Harness::new("one-tap-window", "cs2", both);
    post(&mut harness, cs2("freezetime", 0), 5);
    post(&mut harness, cs2_shots(0, 0, Some(30)), 30);
    post(&mut harness, cs2_shots(1, 1, Some(29)), 31);
    post(&mut harness, cs2("over", 1), 40);
    post(&mut harness, cs2("freezetime", 0), 46);
    harness.run_to(at(60));
    let clips = harness.auto_clips(1);
    let (api, secs) = (EventSource::GameApi, TimeSpan::from_secs);
    assert_eq!(markers(&clips[0]), [("one_tap", secs(7), api)], "7 s before it");
    assert!(
        near(clips[0].duration, secs(9)),
        "the One-tap row's 7 s and 2 s: {}",
        clips[0].duration
    );
    harness.end();
}

#[test]
fn push_events_route_only_to_a_session_of_their_game_with_its_integration_installed() {
    let _watchdog = Watchdog::new("push routing", Duration::from_secs(60));
    let both = installed(&["cs2", "dota-2"]);
    // Dota 2 posts while CS2 runs; Dota 2 runs but the user removed its integration.
    for (name, game, settings) in
        [("other-game", "cs2", both), ("removed", "dota-2", installed(&[]))]
    {
        let mut harness = Harness::new(name, game, settings);
        post(&mut harness, dota(0), 99);
        post(&mut harness, dota(1), 100);
        harness.run_to(at(120));
        let recent = harness.control.holder_run().events.within(at(0), at(150)).count();
        let stats = harness.control.holder_run().policy.stats();
        assert_eq!((recent, stats.requests), (0, 0), "{name}");
        assert!(harness.saved().is_empty(), "{name}");
        harness.end();
    }
}
