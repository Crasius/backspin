//! The log reader on synthetic lines in the masked shapes of a real log (module doc of
//! `log`): no line of a real log is in this file. The match id and the address are made up.

use bsp_integration::{LogFact, LogMatch, LogTracker};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::event::RoundState;
use bsp_model::time::WallTime;

use super::{MODES, ROUND_BREAK, RiotMatch, ValorantLog};

/// A made-up match id in the log's form.
const MATCH: &str = "0a1b2c3d-0000-4000-8000-00000000000f";
/// 2026-11-16 10:00:00 UTC.
const BASE: i64 = 1_763_287_200_000;

fn wall(secs: i64) -> WallTime {
    WallTime::from_unix_millis(BASE + secs * 1000)
}

/// `text` as the log writes it at `secs` after [`BASE`].
fn line(secs: i64, text: &str) -> String {
    let c = wall(secs).to_civil();
    format!(
        "[{:04}.{:02}.{:02}-{:02}.{:02}.{:02}:{:03}][123]{text}",
        c.year, c.month, c.day, c.hour, c.minute, c.second, c.millis
    )
}

fn loop_state(secs: i64, from: &str, to: &str) -> String {
    line(secs, &format!("LogPlatformSessionManager: Loopstate changed from {from} to {to}"))
}

fn map_load(secs: i64, map: &str, mode_path: Option<&str>) -> String {
    let url = mode_path.map_or_else(
        || format!("/Game/Maps/{map}/{map}"),
        |path| format!("192.0.2.1:7000/Game/Maps/{map}/{map}?Name=Player?game={path}#1"),
    );
    line(
        secs,
        &format!(
            "LogMapLoadModel: Update: [Map Name: {map} | Changed: TRUE] [Local World: FALSE | \
             Changed: FALSE] [Match Setup: FALSE | Changed: FALSE] [Map Ready: TRUE | Changed: \
             TRUE] [Map Complete: FALSE | Changed: FALSE] [URL: {url}]"
        ),
    )
}

fn match_id(secs: i64, id: &str) -> String {
    line(
        secs,
        &format!(
            "LogLoadTimeMetrics: Display: [Match Load Times] MatchId: {id}, LoadingScreenTime: \
             12.34, PlatformReadyTime: 1.23"
        ),
    )
}

fn round_ended(secs: i64, round: u32) -> String {
    line(
        secs,
        &format!(
            "LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round '{round}'"
        ),
    )
}

fn match_ended(secs: i64) -> String {
    line(
        secs,
        "LogShooterGameState: Match Ended: Completion State: 'Completed'. Winning Team: \
         '00000000-0000-4000-8000-000000000002' (FreeForAll)",
    )
}

const BOMB: &str = "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C";
const DEATHMATCH: &str = "/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C";

/// The game's start: its version, the first loop state and the menus, as a real log has
/// them, with one request line that names the `pd` host.
fn start() -> Vec<String> {
    vec![
        "\u{feff}Log file open, 11/16/26 10:00:00".to_owned(),
        line(0, "LogShooter: Display: CI server version: release-12.04-24-4354757"),
        map_load(1, "Init", None),
        loop_state(2, "INVALID", "INGAME"),
        loop_state(3, "INGAME", "MENUS"),
        map_load(4, "MainMenuV2", None),
        line(
            5,
            "LogPlatformSessionManager: Display: Request [GET \
             https://pd.EU.a.pvp.net/name-service/v2/players] Response Code: [200]",
        ),
    ]
}

/// Every fact `lines` state, in order.
fn facts(log: &mut ValorantLog, lines: &[String]) -> Vec<LogFact> {
    lines.iter().flat_map(|text| log.feed(text).collect::<Vec<_>>()).collect()
}

fn stated(fact: &LogFact) -> Option<&LogMatch> {
    match fact {
        LogFact::Match { current, .. } => current.as_ref(),
        LogFact::Round { .. } | LogFact::MatchEnded { .. } => None,
    }
}

fn facet(kind: FacetKind, value: &str) -> Facet {
    Facet { kind, value: value.to_owned() }
}

/// A Deathmatch as a real log has it: entered, its mode and map named, its id, its end and
/// then its one round line, the menus. Its round line states no next round: the match is over.
#[test]
fn a_deathmatch_is_stated_with_its_mode_map_and_key_and_ends_with_its_report_query() {
    let mut log = ValorantLog::default();
    let mut lines = start();
    lines.extend([
        loop_state(10, "MENUS", "INGAME"),
        map_load(12, "Pitt", None),
        map_load(13, "Pitt", Some(DEATHMATCH)),
        map_load(14, "Pitt", Some(DEATHMATCH)),
        match_id(20, &MATCH.to_ascii_uppercase()),
        match_ended(500),
        round_ended(501, 0),
        loop_state(530, "INGAME", "MENUS"),
    ]);
    let facts = facts(&mut log, &lines);
    let current = stated(&facts[0]).expect("the mode names the match");
    assert_eq!((current.started, current.key.as_deref()), (wall(10), None));
    assert_eq!((current.mode.key, current.mode_value.as_str()), ("deathmatch", "Deathmatch"));
    let filed = [facet(FacetKind::Mode, "Deathmatch"), facet(FacetKind::Map, "Pearl")];
    assert_eq!(current.facets, filed);
    let keyed = stated(&facts[1]).expect("the id names it again");
    assert_eq!(keyed.key.as_deref(), Some(MATCH), "read in lowercase");
    let rest = &facts[2..];
    let expected = [
        LogFact::MatchEnded { at: wall(500) },
        LogFact::Round { at: wall(501), state: RoundState::Over, round: Some(0) },
        LogFact::Match { at: wall(530), current: None },
    ];
    assert_eq!(rest, expected, "no round of its own, no next round after the end");
    let query = log.report_query().expect("the match ended");
    let expected = RiotMatch {
        id: MATCH.to_owned(),
        pd_host: "pd.eu.a.pvp.net".to_owned(),
        client_version: "release-12.04-24-4354757".to_owned(),
    };
    assert_eq!(query.get::<RiotMatch>(), Some(&expected));
    assert!(log.report_query().is_none(), "once per match");
}

/// A bomb match plays its first round from the map load and each next one [`ROUND_BREAK`] after
/// the end before; leaving it before its end hands its query over.
#[test]
fn a_bomb_match_states_its_rounds_and_leaving_it_hands_the_query_over() {
    let mut log = ValorantLog::default();
    let mut lines = start();
    lines.extend([
        loop_state(10, "MENUS", "INGAME"),
        map_load(13, "Ascent", Some(BOMB)),
        match_id(20, MATCH),
        round_ended(120, 0),
        round_ended(230, 1),
        loop_state(240, "INGAME", "MENUS"),
    ]);
    let facts = facts(&mut log, &lines);
    let rounds: Vec<(WallTime, RoundState, Option<u32>)> = facts
        .iter()
        .filter_map(|fact| match fact {
            LogFact::Round { at, state, round } => Some((*at, *state, *round)),
            LogFact::Match { .. } | LogFact::MatchEnded { .. } => None,
        })
        .collect();
    let next = |secs: i64| WallTime::from_unix_millis(wall(secs).as_unix_millis() + 7000);
    assert_eq!(ROUND_BREAK.as_millis(), 7000);
    let expected = [
        (wall(13), RoundState::Playing, Some(0)),
        (wall(120), RoundState::Over, Some(0)),
        (next(120), RoundState::Playing, Some(1)),
        (wall(230), RoundState::Over, Some(1)),
        (next(230), RoundState::Playing, Some(2)),
    ];
    assert_eq!(rounds, expected);
    let current = stated(&facts[0]).expect("the match");
    assert_eq!(current.mode.key, "standard");
    assert_eq!(current.facets[0], facet(FacetKind::Mode, "Competitive, Unrated and Premier"));
    assert_eq!(facts.last(), Some(&LogFact::Match { at: wall(240), current: None }));
    let query = log.report_query().expect("the player left it");
    assert_eq!(query.get::<RiotMatch>().map(|q| q.id.as_str()), Some(MATCH));
}

/// A path we do not know is "Other modes", on, filed under its asset's folder; a map we do not
/// know keeps its code name; every known mode's path finds its mode.
#[test]
fn an_unknown_mode_path_is_other_modes_and_known_paths_find_their_modes() {
    let mut log = ValorantLog::default();
    let lines = [
        loop_state(10, "MENUS", "INGAME"),
        map_load(13, "Skirmish_A", Some("/Game/GameModes/Skirmish/SkirmishGameMode.Skirmish_C")),
    ];
    let facts = facts(&mut log, &lines);
    let current = stated(&facts[0]).expect("the match");
    assert_eq!(
        (current.mode.key, current.mode.switch, current.mode.on_by_default),
        ("other", false, true)
    );
    let filed = [facet(FacetKind::Mode, "Skirmish"), facet(FacetKind::Map, "Skirmish_A")];
    assert_eq!(current.facets, filed);
    assert_eq!(facts.len(), 1, "no round of its own");

    let paths = [
        ("/Game/GameModes/QuickBomb/QuickBombGameMode.QuickBombGameMode_C", "spike_rush"),
        (
            "/Game/GameModes/_Development/Swiftplay_EndOfRoundCredits/Swiftplay_EoRCredits.X_C",
            "swiftplay",
        ),
        ("/Game/GameModes/OneForAll/OneForAll_GameMode.OneForAll_GameMode_C", "replication"),
        ("/Game/GameModes/GunGame/GunGameTeamsGameMode.GunGameTeamsGameMode_C", "escalation"),
        ("/Game/GameModes/HURM/HURMGameMode.HURMGameMode_C", "team_deathmatch"),
        ("/Game/GameModes/ShootingRange/ShootingRangeGameMode.ShootingRangeGameMode_C", "range"),
    ];
    for (path, key) in paths {
        let mut log = ValorantLog::default();
        let lines = [loop_state(10, "MENUS", "INGAME"), map_load(13, "Range", Some(path))];
        let facts = self::facts(&mut log, &lines);
        assert_eq!(stated(&facts[0]).map(|m| m.mode.key), Some(key), "{path}");
    }
    let keys: Vec<&str> = MODES.iter().filter(|mode| mode.on_by_default).map(|m| m.key).collect();
    assert_eq!(keys, ["standard", "swiftplay", "spike_rush", "replication", "other"]);
}

/// A truncated line, a line without a time, a malformed id and a host that is not Riot's state
/// nothing; the game's start alone states no match.
#[test]
fn truncated_and_foreign_lines_state_nothing() {
    let mut log = ValorantLog::default();
    let full = loop_state(10, "MENUS", "INGAME");
    let lines = [
        full.get(..12).unwrap().to_owned(),
        "Loopstate changed from MENUS to INGAME".to_owned(),
        line(11, "LogPlatformSessionManager: Request [GET https://pd.evil.example.com/x]"),
    ];
    assert_eq!(facts(&mut log, &start()), [], "the start loads no mode");
    assert_eq!(facts(&mut log, &lines), []);
    let lines = [
        full,
        match_id(12, "not-an-id"),
        map_load(13, "Bonsai", Some(BOMB)).get(..60).unwrap().to_owned(),
        match_ended(14),
        loop_state(15, "INGAME", "MENUS"),
    ];
    assert_eq!(facts(&mut log, &lines), [], "no mode was read, so no match");
    assert!(log.report_query().is_none(), "no id, no query");
}

/// A new file after a game restart is read by a new reader: it states the new match from its own
/// lines, and without the new file's version and host it has no query.
#[test]
fn a_new_file_after_a_restart_starts_over() {
    let mut first = ValorantLog::default();
    let mut lines = start();
    lines.extend([loop_state(10, "MENUS", "INGAME"), map_load(13, "Ascent", Some(BOMB))]);
    assert_eq!(facts(&mut first, &lines).len(), 2, "the match and its first round");
    let mut second = ValorantLog::default();
    let lines = [
        loop_state(600, "MENUS", "INGAME"),
        map_load(603, "Port", Some(DEATHMATCH)),
        match_id(604, MATCH),
        match_ended(900),
    ];
    let facts = facts(&mut second, &lines);
    let current = stated(&facts[0]).expect("the new match");
    assert_eq!((current.started, current.mode.key), (wall(600), "deathmatch"));
    assert_eq!(current.facets[1], facet(FacetKind::Map, "Icebox"));
    assert!(second.report_query().is_none(), "this file named no host and no version yet");
}
