//! A log source on the control thread (rule `testing`, engine level): a synthetic VALORANT log
//! session, its lines read by the game's own line reader as the tail thread reads them and sent
//! as `ControlMessage::Log` stamped on arrival, with the kills as the HUD detector sends them,
//! through the real control and disk paths (the harness of `detect_tests`). One clip per round
//! holds that round's kills and is filed under the match's mode and map; a Deathmatch the user
//! keeps off makes none and stores none; its facts are kept and its query goes to the match
//! report, which these tests keep switched off. The tail
//! thread the watch runs reads a file that does not exist, so no real log is read.

use bsp_events::log_tail::LogTailThread;
use bsp_integration::{DynLogTracker, Game};
use bsp_model::clip::{Facet, FacetKind};
use bsp_model::game::{GameSource, SourceState};
use bsp_model::time::WallTime;
use bsp_testkit::Watchdog;

use super::detect_tests::{Harness, KILL, at, edit_rules, moments, settings};
use super::*;
use crate::stats_files::Arrival;
use crate::test_kinds::declared;

const VALORANT: &str = "valorant";
/// The harness's wall clock at its time zero (`detect_tests`).
const WALL_AT_ZERO: i64 = 1_762_500_000_000;
const BOMB: &str = "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C";
const DEATHMATCH: &str = "/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C";

fn valorant() -> &'static Game {
    bsp_games::by_id(&GameId::new(VALORANT)).expect("VALORANT is registered")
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

/// The lines of a match entered at `secs` in the mode `path` on `map`, its version, its `pd`
/// host and a made-up id.
fn entered(secs: i64, path: &str, map: &str) -> Vec<String> {
    vec![
        line(0, "LogShooter: Display: CI server version: release-12.04-24-4354757"),
        line(1, "LogPlatformSessionManager: Request [GET https://pd.eu.a.pvp.net/x] Code: [200]"),
        line(secs, "LogPlatformSessionManager: Loopstate changed from MENUS to INGAME"),
        line(
            secs + 3,
            &format!(
                "LogMapLoadModel: Update: [Map Name: {map} | Changed: TRUE] [Map Ready: TRUE | \
                 Changed: TRUE] [URL: 192.0.2.1:7000/Game/Maps/{map}/{map}?game={path}#1]"
            ),
        ),
        line(
            secs + 5,
            "LogLoadTimeMetrics: Display: [Match Load Times] MatchId: \
             0a1b2c3d-0000-4000-8000-00000000000f, LoadingScreenTime: 1.00",
        ),
    ]
}

fn round_ended(secs: i64, round: u32) -> String {
    line(
        secs,
        &format!(
            "LogShooterGameState: Warning: AShooterGameState::OnRoundEnded for round '{round}'"
        ),
    )
}

/// The game's log as the tail thread hands it over: one tracker for the session.
struct Log {
    tracker: Box<dyn DynLogTracker>,
}

impl Log {
    /// The tail watches the game (its thread reads a file that does not exist) and the file
    /// reads.
    fn start(harness: &mut Harness, name: &str) -> Self {
        let missing = std::env::temp_dir()
            .join(format!("bsp-engine-log-{}-{name}", std::process::id()))
            .join("ShooterGame.log");
        let start = |game: &'static Game, def| {
            LogTailThread::start(game.game_id(), def, missing.clone(), |_: LogUpdate| {})
                .map_err(|error| error.to_string())
        };
        let fail = |what: &str, why: String| panic!("{what}: {why}");
        harness.control.log.follow(&[valorant()], at(0), start, fail);
        let tracker = valorant().log.as_ref().expect("VALORANT reads its log").tracker.tracker();
        send(harness, LogUpdate::Reading(GameId::new(VALORANT)), 1);
        Self { tracker }
    }

    /// The tail read `lines` at `secs`: their facts in one update, then a report query.
    fn read(&mut self, harness: &mut Harness, lines: &[String], secs: i64) {
        let mut facts = Vec::new();
        let mut reports = Vec::new();
        for text in lines {
            self.tracker.feed(text, &mut |fact| facts.push(fact));
            reports.extend(self.tracker.report_query());
        }
        let game = GameId::new(VALORANT);
        send(harness, LogUpdate::Facts(game.clone(), facts), secs);
        for query in reports {
            send(harness, LogUpdate::Report(game.clone(), query), secs);
        }
    }
}

/// The tail's sink delivered `update` at `secs`.
fn send(harness: &mut Harness, update: LogUpdate, secs: i64) {
    harness.run_to(at(secs));
    let arrival = Arrival { at: at(secs), wall: wall(secs) };
    harness.control.handle(ControlMessage::Log(Box::new(update), arrival));
}

/// The settings with VALORANT's Kill target on and its match report off (its default): the
/// log is under test here, and the report's real fetch would read the Riot Client's lockfile
/// (`report::tests` runs VALORANT's report over an I/O of its own).
fn kills_on() -> Settings {
    let mut settings = settings();
    edit_rules(&mut settings, VALORANT, |rules| {
        rules.target_mut(KILL).expect("VALORANT declares kills").enabled = true;
    });
    settings
}

fn filed(mode: &str, map: &str) -> Vec<Facet> {
    let facet = |kind, value: &str| Facet { kind, value: value.to_owned() };
    vec![facet(FacetKind::Mode, mode), facet(FacetKind::Map, map)]
}

/// The status of VALORANT's log source in the list published last.
fn log_state(harness: &mut Harness) -> Option<SourceState> {
    let lists = harness.integration_lists();
    let entry = lists.last()?.iter().find(|entry| entry.game.as_str() == VALORANT)?.clone();
    entry.sources.into_iter().find(|s| s.source == GameSource::LogFile).map(|s| s.state)
}

/// A bomb match: the kills of a round, one after its end among them, make one clip,
/// cut once the next round starts by the log's round end and the game's break; the next
/// round's kills make the next. A kill in the menus before the match makes nothing.
#[test]
fn each_round_of_a_logged_match_is_one_clip_with_its_kills_and_the_matchs_facets() {
    let _watchdog = Watchdog::new("log rounds", Duration::from_secs(60));
    let mut harness = Harness::new("log-rounds", VALORANT, kills_on());
    let mut log = Log::start(&mut harness, "rounds");
    let kill = declared(VALORANT, KILL);
    harness.detect(kill, 3);
    log.read(&mut harness, &entered(5, BOMB, "Ascent"), 11);
    harness.run_to(at(12));
    assert_eq!(log_state(&mut harness), Some(SourceState::Receiving));
    harness.detect(kill, 20);
    harness.detect(kill, 25);
    log.read(&mut harness, &[round_ended(60, 0)], 61);
    harness.detect(kill, 62);
    harness.detect(kill, 80);
    harness.detect(kill, 81);
    log.read(&mut harness, &[round_ended(120, 1)], 121);
    harness.run_to(at(140));
    let clips = harness.auto_clips(2);
    assert_eq!(moments(&clips[0]), [KILL; 3], "round 0 with the kill after its end");
    assert_eq!(moments(&clips[1]), [KILL; 2], "round 1");
    let filed = filed("Competitive, Unrated and Premier", "Ascent");
    assert_eq!((&clips[0].facets, &clips[1].facets), (&filed, &filed));
    let run = harness.control.holder_run();
    assert_eq!(run.events.within(at(0), at(4)).count(), 0, "the menus' kill is not stored");
    let ends: Vec<u32> = run.facts.round_ends.iter().map(|(round, _)| *round).collect();
    assert_eq!(ends, [0, 1]);
    assert_eq!(run.facts.round_ends.first().map(|(_, at)| *at), Some(at(60)), "the line's time");
    assert_eq!(run.facts.key.as_deref(), Some("0a1b2c3d-0000-4000-8000-00000000000f"));
    assert_eq!(run.policy.stats().round_ends, 2, "the starts of rounds 1 and 2");
    harness.end();
}

/// The user's per-mode choice: a Deathmatch's kills make no clip and leave no event behind with
/// the default settings, and make their clip by the fight once Deathmatch is on. Either way the
/// match's facts stay, and its query arrives once it ended and goes to the report source.
#[test]
fn a_logged_deathmatch_kept_off_makes_no_clip_and_its_facts_stay_for_the_report() {
    let _watchdog = Watchdog::new("log modes", Duration::from_secs(60));
    let mut deathmatch_on = kills_on();
    let deathmatch = valorant().mode("deathmatch").expect("a VALORANT mode");
    deathmatch_on.integrations.set_auto_clips_in(&valorant().game_id(), deathmatch, true);
    for (name, settings, clips) in [("log-off", kills_on(), 0), ("log-on", deathmatch_on, 1)] {
        let mut harness = Harness::new(name, VALORANT, settings);
        let mut log = Log::start(&mut harness, name);
        log.read(&mut harness, &entered(5, DEATHMATCH, "Pitt"), 11);
        let kill = declared(VALORANT, KILL);
        for secs in [20, 22, 24] {
            harness.detect(kill, secs);
        }
        let off = SourceState::ModeOff { mode: "deathmatch".to_owned(), map: "Pearl".to_owned() };
        let expected = if clips == 0 { off } else { SourceState::Receiving };
        assert_eq!(log_state(&mut harness), Some(expected), "{name}: the status names the mode");
        let end = [
            line(100, "LogShooterGameState: Match Ended: Completion State: 'Completed'."),
            round_ended(101, 0),
            line(120, "LogPlatformSessionManager: Loopstate changed from INGAME to MENUS"),
        ];
        log.read(&mut harness, &end, 121);
        harness.run_to(at(150));
        let recent = harness.control.holder_run().events.within(at(0), at(150)).count();
        if clips == 0 {
            assert!(harness.saved().is_empty(), "{name}");
            assert_eq!(recent, 0, "{name}: nothing stored");
        } else {
            let saved = harness.auto_clips(clips);
            assert_eq!(moments(&saved[0]), [KILL; 3], "{name}");
            assert_eq!(saved[0].facets, filed("Deathmatch", "Pearl"), "{name}");
        }
        let facts = &harness.control.holder_run().facts;
        assert_eq!(
            (facts.ended, facts.round_ends.as_slice()),
            (Some(at(100)), &[(0, at(101))][..])
        );
        // The query arrived and the report source took it: VALORANT declares a report, which
        // drops it while it is switched off.
        assert!(facts.report.is_none() && facts.key.is_some(), "{name}: the query was taken");
        harness.end();
    }
}
