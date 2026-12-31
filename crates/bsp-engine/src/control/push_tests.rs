//! Push events on the control thread (rule `testing`, engine level): payloads of an
//! installed push game save an auto clip with its markers when the session is that game's,
//! through the real control and disk paths (the harness of `detect_tests`); a CS2 payload's round
//! state reaches the trigger policy before its events, and only in a mode the user
//! allows; the clips and the recording of a CS2 match are filed under its mode and map
//! (`crate::clips::facets`). The payloads come as the listener's sink sends them: the game's own
//! code says what the JSON means (`bsp_integration::GameAsk::Push`), sent as
//! `ControlMessage::Gsi` stamped on arrival; no listener runs and no config file is written.

use std::collections::BTreeSet;

use bsp_model::clip::{Facet, FacetKind};
use bsp_model::detect::{Count, Counts};
use bsp_model::event::EventSource;
use bsp_model::game::SourceState;

use super::detect_tests::{Harness, KILL, at, markers, near, settings};
use super::*;

const OWNER: &str = "76561198000000001";

/// What a push game posts: its id and the JSON.
pub(super) struct Payload(pub(super) &'static str, pub(super) String);

/// The player's Dota 2 payload with `kills`, in one match on Radiant.
fn dota(kills: i64) -> Payload {
    Payload(
        "dota-2",
        format!(
            r#"{{"provider":{{"appid":570}},
                "map":{{"matchid":"7000000001","win_team":"none"}},
                "player":{{"steamid":"{OWNER}","team_name":"radiant","kills":{kills},
                           "deaths":0,"assists":0}}}}"#
        ),
    )
}

/// The player's CS2 payload on CT in a live competitive match: the round in `phase`
/// (`freezetime`, `live`, `over`) with `kills` so far; a decided round was won by CT.
pub(super) fn cs2(phase: &str, kills: i64) -> Payload {
    cs2_in("competitive", phase, kills)
}

/// [`cs2`] in a match whose `map.mode` is `mode`.
fn cs2_in(mode: &str, phase: &str, kills: i64) -> Payload {
    cs2_on(mode, "de_mirage", phase, kills)
}

/// [`cs2_in`] on the map `map`.
fn cs2_on(mode: &str, map: &str, phase: &str, kills: i64) -> Payload {
    let won = if phase == "over" { r#","win_team":"CT""# } else { "" };
    Payload(
        "cs2",
        format!(
            r#"{{"provider":{{"appid":730,"steamid":"{OWNER}"}},
                "map":{{"mode":"{mode}","name":"{map}","phase":"live"}},
                "round":{{"phase":"{phase}"{won}}},
                "player":{{"steamid":"{OWNER}","team":"CT",
                           "state":{{"health":100,"round_kills":{kills},"round_killhs":0}}}}}}"#
        ),
    )
}

/// CS2's payload in the main menu: no map.
fn cs2_menu() -> Payload {
    let body = format!(
        r#"{{"provider":{{"appid":730,"steamid":"{OWNER}"}},
            "player":{{"steamid":"{OWNER}","activity":"menu"}}}}"#
    );
    Payload("cs2", body)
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
pub(super) fn post(harness: &mut Harness, payload: Payload, secs: i64) {
    harness.run_to(at(secs));
    arrive(harness, payload, at(secs));
}

/// [`post`] without a wake of the control thread before it.
pub(super) fn arrive(harness: &mut Harness, Payload(game, body): Payload, at: Timestamp) {
    let said = harness.games.pushed(game, body, at);
    harness.control.handle(ControlMessage::Gsi(GameId::new(game), Box::new(said), at));
}

#[test]
fn two_kills_of_the_sessions_push_game_save_one_auto_clip_by_the_trigger_policy() {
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
    harness.end();
}

/// A recording is filed under the facets that hold when it starts and under every match that
/// begins while it runs; the menu after a match leaves it under that match, and the game's end
/// ends what its tracker stated (`crate::clips::facets`, A recording's facets). The harness
/// has no encoder, so the recording writes no file: its slot is read instead
/// (`recording::writer`'s tests write the file from the slot).
#[test]
fn a_recording_is_filed_under_the_match_at_its_start_and_each_later_one() {
    let mut harness = Harness::new("recording-facets", "cs2", installed(&["cs2"]));
    let slot = |harness: &Harness| {
        harness.control.recording.as_ref().map(|(_, recording)| recording.facets())
    };
    post(&mut harness, cs2_on("scrimcomp2v2", "de_vertigo", "live", 0), 10);
    effects::apply_input(&mut harness.control, 0, Input::ToggleRecording { at: at(10) }, "test")
        .unwrap();
    assert_eq!(slot(&harness), Some(filed("Wingman", "de_vertigo")), "the match at its start");
    let now = at(10);
    arrive(&mut harness, cs2_menu(), now);
    assert_eq!(slot(&harness), Some(filed("Wingman", "de_vertigo")), "the menu changes nothing");
    arrive(&mut harness, cs2_in("casual", "live", 0), now);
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

#[test]
fn push_events_route_only_to_a_session_of_their_game_with_its_integration_installed() {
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

/// The game posts `payload` at `secs` to the listener's sink, and the control thread takes what
/// its thread hears from the game's code (`sources::push`).
fn posted(harness: &mut Harness, Payload(game, body): Payload, secs: i64) {
    harness.run_to(at(secs));
    let game = bsp_games::by_id(&GameId::new(game)).expect("a registered game");
    let mut sink = harness.control.payloads.sink();
    assert!(sink(game, &body), "a payload of the game");
    harness.take_next();
}

/// The numbers the detector reads take their turn among the payloads on the way to the game's
/// code (`sources::push`, Numbers), which is asked for them only while a clutch can come of it
/// and in a mode whose auto clips are on. The clutch and the round's kill are one clip, from
/// before the player was alone to after the round's end.
#[test]
fn a_cs2_clutch_is_one_clip_from_before_the_player_was_alone() {
    let mut harness = Harness::new("clutch", "cs2", installed(&["cs2"]));
    let looks = |harness: &Harness| harness.control.holder_run().live.as_ref().unwrap().looks();
    posted(&mut harness, cs2("freezetime", 0), 5);
    assert!(!looks(&harness), "freeze time");
    posted(&mut harness, cs2("live", 0), 10);
    assert!(looks(&harness));
    harness.run_to(at(30) + TimeSpan::from_millis(500));
    let count = |value, secs| Count { value, since: at(secs), before: Some(at(secs)) };
    let counts = Counts { left: count(1, 30), right: count(3, 20) };
    let seen = ControlMessage::Counted(GameId::new("cs2"), counts, "small".into());
    harness.control.arrive(seen);
    harness.take_next();
    posted(&mut harness, cs2("live", 1), 40);
    posted(&mut harness, cs2("over", 1), 60);
    assert!(!looks(&harness), "the round is decided");
    posted(&mut harness, cs2("freezetime", 0), 66);
    harness.run_to(at(70));

    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    let (api, secs) = (EventSource::GameApi, TimeSpan::from_secs);
    // 6 s before the player was alone to 4 s after the round: 24 s to 64 s.
    assert!(near(clips[0].duration, secs(40)), "{}", clips[0].duration);
    let expected = [(KILL, secs(16), api), ("clutch", secs(36), api), ("round_win", secs(36), api)];
    assert_eq!(markers(&clips[0]), expected);
    let clutch = &clips[0].markers[1];
    assert_eq!((clutch.value, clutch.lead), (3, secs(30)));
    assert_eq!(clips[0].event_title().as_deref(), Some("Clutch 1v3, 1 kill"));
    harness.end();
}

/// No look at the picture without a clip to make of it.
#[test]
fn the_picture_is_not_read_in_a_mode_kept_off_or_without_the_integration() {
    let rows = [
        ("look-mode", installed(&["cs2"]), cs2_in("casual", "live", 0)),
        ("look-removed", installed(&[]), cs2("live", 0)),
    ];
    for (name, settings, payload) in rows {
        let mut harness = Harness::new(name, "cs2", settings);
        post(&mut harness, payload, 10);
        let live = harness.control.holder_run().live.as_ref().unwrap();
        assert!(!(live.detector_on() && live.looks()), "{name}");
        harness.end();
    }
}
