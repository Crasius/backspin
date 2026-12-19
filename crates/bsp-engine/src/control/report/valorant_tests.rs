//! VALORANT's match report on the control thread (rule `testing`, engine level): VALORANT's own
//! report definition, its own fetch and parser and its own log reader, with only the I/O
//! scripted. The game's log lines (in the masked shapes of `log_tail_tests`) give the report
//! query; the run's facts are stated as the log source states them; the real fetch thread runs
//! VALORANT's fetch over an I/O that serves an invented lockfile, invented tokens and a synthetic
//! match-details answer. No file of the Riot Client is read and nothing is dialled.
//!
//! The match starts at 10 s, the report's zero. In round `n` the player kills at `5 + 20 n` and
//! `8 + 20 n` s of the report, a teammate the round's last enemy at `17 + 20 n` s, and the log
//! ends the round at `27 + 20 n` s of the engine (VALORANT's anchor lag is 0). Two kills are the
//! multi-kill's lowest tier, with 12 s before and 4 s after; the test switches Multi-kill on and
//! Kill off itself, whatever VALORANT ships (both on), since a kill with Kill on
//! brings the Kill row's seconds (`bsp_policy`). So round `n`'s clip is `3 + 20 n` to
//! `22 + 20 n` s and holds a first blood and a kill.

use std::sync::LazyLock;
use std::time::Duration;

use bsp_integration::{
    Answer, Game, HeaderValue, LogQuery, ReportError, ReportFetch, ReportFetchDef, ReportIo,
    ReportRoot, Secret,
};
use bsp_model::clip::{ClipKind, Facet, FacetKind};
use bsp_model::time::WallTime;
use bsp_testkit::Watchdog;

use super::super::detect_tests::{Harness, at, edit_rules, markers, settings};
use super::super::{Scope, clips as control_clips};
use super::*;

const VALORANT: &str = "valorant";
/// The harness's wall clock at its time zero (`detect_tests`).
const WALL_AT_ZERO: i64 = 1_762_500_000_000;
const OWNER: &str = "a0000000-0000-4000-8000-000000000001";
const MATCH: &str = "0a1b2c3d-0000-4000-8000-00000000000f";
const ROUNDS: u32 = 4;

fn registered() -> &'static Game {
    bsp_games::by_id(&GameId::new(VALORANT)).expect("VALORANT is registered")
}

/// VALORANT as the registry ships it, its report's fetch replaced by [`Offline`]; its log
/// source is left out, since the test states the facts itself.
static SCRIPTED: LazyLock<Game> = LazyLock::new(|| {
    let game = registered();
    let def = game.report.as_ref().expect("VALORANT has a match report");
    Game {
        modes: game.modes,
        rounds: game.rounds,
        events: game.events,
        report: Some(ReportDef {
            provider: def.provider,
            hosts: def.hosts,
            loopback_root: def.loopback_root,
            on_by_default: def.on_by_default,
            holds: def.holds,
            anchor_lag: def.anchor_lag,
            fetch: ReportFetchDef::of::<Offline>(),
        }),
        ..Game::listed(game.id, game.name, game.executables, game.steam_app_id)
    }
});

/// VALORANT's own fetch over [`RiotIo`]: its query is the query VALORANT's log reader handed
/// over.
struct Offline;

impl ReportFetch for Offline {
    type Query = LogQuery;

    fn fetch(_io: &mut dyn ReportIo, of: &LogQuery) -> Result<MatchReport, ReportError> {
        let def = registered().report.as_ref().expect("VALORANT has a match report");
        def.fetch.fetch(&mut RiotIo, of)
    }
}

/// The Riot Client and Riot, scripted: an invented lockfile and tokens, the synthetic match.
struct RiotIo;

impl ReportIo for RiotIo {
    fn read_file(&mut self, _: ReportRoot, _: &[&str]) -> Result<String, ReportError> {
        Ok("Riot Client:1:50123:invented:https".to_owned())
    }

    fn loopback_get(
        &mut self,
        _: u16,
        _: &str,
        _: (&str, &Secret),
    ) -> Result<Vec<u8>, ReportError> {
        let tokens = format!(r#"{{"accessToken":"a","token":"e","subject":"{OWNER}"}}"#);
        Ok(tokens.into_bytes())
    }

    fn get(
        &mut self,
        host: &str,
        path: &str,
        _: &[(&str, HeaderValue<'_>)],
    ) -> Result<Answer, ReportError> {
        assert_eq!(
            (host, path),
            ("pd.eu.a.pvp.net", &*format!("/match-details/v1/matches/{MATCH}"))
        );
        Ok(Answer { status: 200, retry_after: None, body: details().into_bytes() })
    }
}

/// The synthetic match-details answer of the module doc, in the documented shape.
fn details() -> String {
    let player =
        |subject: &str, team: &str| format!(r#"{{"subject":"{subject}","teamId":"{team}"}}"#);
    let mate = "b0000000-0000-4000-8000-000000000001";
    let enemy = |n: u32| format!("c0000000-0000-4000-8000-00000000000{n}");
    let kill = |round: u32, secs: i64, killer: &str, victim: &str| {
        let game = (secs + 20 * i64::from(round)) * 1000;
        format!(
            r#"{{"gameTime":{game},"roundTime":{},"killer":"{killer}","victim":"{victim}","assistants":[],"finishingDamage":{{"damageType":"Weapon"}},"round":{round}}}"#,
            secs * 1000 - 2000
        )
    };
    let kills: Vec<String> = (0..ROUNDS)
        .flat_map(|n| {
            [
                kill(n, 5, OWNER, &enemy(1)),
                kill(n, 8, OWNER, &enemy(2)),
                kill(n, 17, mate, &enemy(3)),
            ]
        })
        .collect();
    let rounds: Vec<String> = (0..ROUNDS)
        .map(|n| {
            format!(
                r#"{{"roundNum":{n},"roundResultCode":"Elimination","roundCeremony":"CeremonyDefault","winningTeam":"Blue","playerStats":[]}}"#
            )
        })
        .collect();
    format!(
        r#"{{"matchInfo":{{"matchId":"{MATCH}","queueID":"competitive","provisioningFlowID":"Matchmaking","gameLengthMillis":{},"gameStartMillis":1770000000000}},"players":[{},{},{}],"teams":[{{"teamId":"Red","won":true}}],"roundResults":[{}],"kills":[{}]}}"#,
        (20 * i64::from(ROUNDS)) * 1000,
        player(OWNER, "Blue"),
        player(mate, "Blue"),
        player(&enemy(1), "Red"),
        rounds.join(","),
        kills.join(",")
    )
}

fn wall(secs: i64) -> WallTime {
    WallTime::from_unix_millis(WALL_AT_ZERO + secs * 1000)
}

/// `text` as VALORANT writes it at `secs`, in the masked shapes of a real log.
fn line(secs: i64, text: &str) -> String {
    let c = wall(secs).to_civil();
    format!(
        "[{:04}.{:02}.{:02}-{:02}.{:02}.{:02}:{:03}][ 42]{text}",
        c.year, c.month, c.day, c.hour, c.minute, c.second, c.millis
    )
}

/// The query VALORANT's own log reader hands over for a bomb match that ended at `end`.
fn logged_query(end: i64) -> LogQuery {
    let log = registered().log.as_ref().expect("VALORANT reads its log");
    let mut tracker = log.tracker.tracker();
    let lines = [
        line(0, "LogShooter: Display: CI server version: release-12.04-24-4354757"),
        line(1, "LogPlatformSessionManager: Request [GET https://pd.eu.a.pvp.net/x] Code: [200]"),
        line(10, "LogPlatformSessionManager: Loopstate changed from MENUS to INGAME"),
        line(
            11,
            "LogMapLoadModel: Update: [Map Name: Ascent | Changed: TRUE] [URL: \
             192.0.2.1:7000/Game/Maps/Ascent/Ascent?game=/Game/GameModes/Bomb/\
             BombGameMode.BombGameMode_C#1]",
        ),
        line(12, &format!("LogLoadTimeMetrics: Display: [Match Load Times] MatchId: {MATCH}, X")),
        line(end, "LogShooterGameState: Match Ended: Completion State: 'Completed'."),
    ];
    let mut query = None;
    for text in &lines {
        tracker.feed(text, &mut |_| {});
        query = query.or_else(|| tracker.report_query());
    }
    query.expect("the log hands the ended match over")
}

/// Wakes the control thread, which takes the query and starts the fetch, blocks on the control
/// channel until the fetch's result arrived (the clock stays where it is), then wakes it until
/// the report's cut is done; each wake takes the disk reports of its jobs (`Harness::run_to`).
fn await_cut(harness: &mut Harness) {
    let wake = |harness: &mut Harness| {
        let now = harness.control.clock.now();
        harness.run_to(now + TimeSpan::from_millis(250));
    };
    wake(harness);
    assert_eq!(harness.control.runs[0].report.fetches, 1, "the fetch started");
    while harness.control.runs[0].report.fetch.is_some() {
        harness.take_next();
    }
    while harness.control.runs[0].report.tally.is_some() {
        wake(harness);
    }
}

#[test]
fn a_valorant_match_reported_by_riot_gives_one_clip_a_round_with_the_owners_kills() {
    let _watchdog = Watchdog::new("valorant report walkthrough", Duration::from_secs(120));
    // The rounds follow each other closer than the tests' 15 s pause between clips.
    let mut settings = settings();
    // The rules are the test's own, not the shipped defaults (module doc): a change of the
    // defaults (Kill on, which makes the clip end at the Kill row's 3 s) runs only
    // `game-valorant`'s tests, not this one.
    edit_rules(&mut settings, VALORANT, |rules| {
        rules.cooldown = TimeSpan::ZERO;
        rules.target_mut("multi_kill").expect("VALORANT declares it").enabled = true;
        rules.target_mut("kill").expect("VALORANT declares it").enabled = false;
    });
    settings.integrations.set_report(&GameId::new(VALORANT), true, false);
    let mut harness = Harness::session("report-valorant", VALORANT, settings);
    harness.control.scope = Scope::default().with_integration(&SCRIPTED);
    harness.control.catalog = harness.control.scope.listed();
    control_clips::name_game(&mut harness.control, 0);
    harness.stream();

    let standard = SCRIPTED.mode("standard").expect("VALORANT's bomb modes");
    harness.run_to(at(10));
    let facts = &mut harness.control.runs[0].facts;
    facts.stated();
    facts.entered(at(10), standard, Some(MATCH), Some("Ascent"));
    for round in 0..ROUNDS {
        let end = 27 + 20 * i64::from(round);
        harness.run_to(at(end));
        harness.control.runs[0].facts.round_ended(round, at(end));
    }
    let end = 10 + 20 * i64::from(ROUNDS);
    harness.run_to(at(end));
    let facts = &mut harness.control.runs[0].facts;
    facts.match_ended(at(end));
    facts.left();
    harness.run_to(at(end + 2));
    harness.control.runs[0].facts.report = Some(LogQuery::new(logged_query(end)));
    await_cut(&mut harness);

    assert_eq!(harness.failures(), Vec::<(String, String)>::new(), "the report read");
    assert_eq!(harness.saved().len(), 4, "one auto clip a round");
    let clips = harness.auto_clips(4);
    let competitive = vec![Facet { kind: FacetKind::Mode, value: "Competitive".to_owned() }];
    for (round, clip) in (0_i64..).zip(&clips) {
        assert_eq!(clip.kind, ClipKind::Auto);
        assert_eq!(clip.created, wall(22 + 20 * round), "round {round}: dated at its window's end");
        let marked: Vec<&str> = markers(clip).into_iter().map(|(id, ..)| id).collect();
        assert_eq!(marked, ["first_blood", "kill"], "round {round}: the player's two kills");
        assert_eq!(clip.facets, competitive, "round {round}: the queue from Riot");
    }
    harness.end();
}

/// VALORANT's report is off by default: its run holds no
/// match and asks nothing until the user switches the report on, and then holds its match.
#[test]
fn valorants_report_is_off_by_default_and_its_hold_follows_the_switch() {
    assert!(!registered().report.as_ref().expect("a report").on_by_default);
    let mut harness = Harness::new("report-valorant-default", VALORANT, settings());
    harness.control.scope = Scope::default().with_integration(&SCRIPTED);
    harness.control.catalog = harness.control.scope.listed();
    assert_eq!(hold_for(&harness.control, 0), None, "no hold while the report is off");
    let (owner, held) = ring_plans(&harness.control, 0);
    assert_eq!(held, None);
    let report = SCRIPTED.report.as_ref().expect("a report");
    let game = GameId::new(VALORANT);
    harness.control.runs[0].settings.integrations.set_report(&game, true, false);
    assert_eq!(hold_for(&harness.control, 0), Some(report.holds), "switched on: the match");
    assert_eq!(ring_plans(&harness.control, 0).0, owner, "the user's plan stays");
    harness.end();
}
