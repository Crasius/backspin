//! The settings of a run's game on the control thread (module doc of `settings`), on the
//! detector tests' harness (`detect_tests`): a run of THE FINALS buffering on a ring the test
//! fills, without threads, a device or a capture. A pipeline that starts is a test stage
//! (`Scope::with_test_stages`): a restart shows as a new start on a new ring.
//!
//! Settings files of earlier versions (`bsp_model::settings`, module `auto_clips::file`) are
//! tested here too, where a loaded file meets the kinds the games declare (`bsp_games`): the
//! fixtures of `bsp-store` load through its settings file reader, and each game's rule table is
//! held against what the file's version gave that game.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bsp_integration::Game;
use bsp_model::control::PipelineCommand;
use bsp_model::event::{ClipDefault, Event, EventSource};
use bsp_model::game::GameId;
use bsp_model::settings::{GameField, RateControl, RuleTable, Settings, version_2_target};
use bsp_model::time::{Clock, TimeSpan};
use bsp_model::units::{Bitrate, ByteSize};
use bsp_policy::TriggerPolicy;
use bsp_store::{AppPaths, settings_file};
use bsp_testkit::Watchdog;

use super::super::detect_tests::{Harness, at, edit_rules, near, settings};
use super::super::{ControlMessage, Scope};
use super::take_sent;
use crate::config;
use crate::test_kinds::declared;

fn finals() -> GameId {
    GameId::new("the-finals")
}

fn secs(secs: i64) -> TimeSpan {
    TimeSpan::from_secs(secs)
}

/// `sent` with `game`'s own values of `fields` taken from `own`.
fn with_own(mut sent: Settings, game: &GameId, fields: &[GameField], own: &Settings) -> Settings {
    for field in fields {
        sent.per_game.set(game, *field, own);
    }
    sent
}

#[test]
fn another_games_own_settings_change_nothing_for_the_session() {
    let _watchdog = Watchdog::new("settings of another game", Duration::from_secs(60));
    let mut harness = Harness::new("settings-other", "the-finals", settings());
    let ring = Arc::clone(harness.control.holder_run().live.as_ref().unwrap().ring());
    let (budget, span) = (ring.budget(), ring.outer().buffer_span);
    let before = harness.control.holder_run().settings.clone();

    // Everything that would restart or shrink the session, as CS2's own.
    let mut theirs = settings();
    theirs.recording.frame_rate = 30;
    theirs.recording.replay_buffer = secs(30);
    theirs.recording.rate_control = RateControl::Quality(30);
    theirs.audio.system = !theirs.audio.system;
    let fields = [
        GameField::FrameRate,
        GameField::ReplayBuffer,
        GameField::RateControl,
        GameField::SystemAudio,
    ];
    let sent = with_own(settings(), &GameId::new("cs2"), &fields, &theirs);
    take_sent(&mut harness.control, &sent);

    let live = harness.control.holder_run().live.as_ref().expect("the pipeline stays");
    assert!(Arc::ptr_eq(&ring, live.ring()));
    assert_eq!((ring.budget(), ring.outer().buffer_span), (budget, span));
    assert_eq!(live.rate_changed(), None);
    let after = &harness.control.holder_run().settings;
    assert_eq!((after.recording, &after.audio), (before.recording, &before.audio));
    assert!(harness.control.holder_run().session.buffering());
    assert_eq!(harness.failures(), []);
    harness.end();
}

#[test]
fn the_runs_game_takes_a_live_change_and_keeps_its_pipeline_and_its_ring() {
    let _watchdog = Watchdog::new("live settings", Duration::from_secs(60));
    let mut harness = Harness::new("settings-live", "the-finals", settings());
    let ring = Arc::clone(harness.control.holder_run().live.as_ref().unwrap().ring());
    assert!(ring.outer().buffer_span > secs(140), "the harness's ring holds 150 s");

    let mut own = settings();
    own.recording.replay_buffer = secs(30);
    own.recording.cursor = !own.recording.cursor;
    let fields = [GameField::ReplayBuffer, GameField::Cursor];
    let sent = with_own(settings(), &finals(), &fields, &own);
    take_sent(&mut harness.control, &sent);

    let live = harness.control.holder_run().live.as_ref().expect("the pipeline stays");
    assert!(Arc::ptr_eq(&ring, live.ring()), "the same ring");
    assert!(harness.control.holder_run().session.buffering());
    let span = ring.outer().buffer_span;
    assert!(span >= secs(29) && span <= secs(31), "evicted down to the new length: {span}");
    let in_force = &harness.control.holder_run().settings;
    assert_eq!(in_force.recording.replay_buffer, secs(30));
    assert_eq!(in_force.recording.cursor, own.recording.cursor);
    assert_eq!(ring.budget(), config::ring_budget(&in_force.recording, &in_force.audio));
    assert_eq!(harness.failures(), []);

    // The all-games length changes: the game keeps its own, so nothing happens.
    let mut all_games = sent.clone();
    all_games.recording.replay_buffer = secs(300);
    take_sent(&mut harness.control, &all_games);
    assert!(ring.outer().buffer_span <= secs(31));
    assert_eq!(harness.control.holder_run().settings.recording.replay_buffer, secs(30));
    harness.end();
}

/// NVENC refuses a bitrate above the level of its stream (`live::changes`, Rate control): the
/// live change is on its way, the encoder thread reports the refusal, and the next wake restarts
/// the pipeline on the run's settings (`Run::settings`).
#[test]
fn a_rate_control_the_encoder_refused_restarts_the_pipeline_at_the_next_wake() {
    let _watchdog = Watchdog::new("refused rate", Duration::from_secs(60));
    let mut harness = Harness::new("settings-refused", "the-finals", settings());
    let mut own = settings();
    own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(300));
    let sent = with_own(settings(), &finals(), &[GameField::RateControl], &own);
    take_sent(&mut harness.control, &sent);
    let wake = |harness: &mut Harness| {
        let now = harness.control.clock.now();
        harness.run_to(now + secs(1));
    };
    wake(&mut harness);
    let live =
        harness.control.holder_run().live.as_ref().expect("a live change keeps the pipeline");
    assert!(live.rate_changed().is_some(), "the rate control went to the encoder");
    assert_eq!(harness.failures(), []);

    harness.control.holder_run().live.as_ref().unwrap().encoder_health().refuse_rate();
    wake(&mut harness);
    assert_eq!(harness.stages().starts(&finals()), 1, "the pipeline restarted once");
    let live = harness.control.holder_run().live.as_ref().expect("a pipeline runs");
    assert_eq!(live.rate_changed(), None, "a new pipeline");
    assert_eq!(harness.failures(), []);
    let in_force = &harness.control.holder_run().settings;
    assert_eq!(in_force.recording.rate_control, own.recording.rate_control);
    harness.end();
}

#[test]
fn what_the_session_was_built_on_restarts_its_pipeline() {
    let _watchdog = Watchdog::new("restart settings", Duration::from_secs(60));
    let mut harness = Harness::new("settings-restart", "the-finals", settings());
    let mut own = settings();
    own.recording.frame_rate = 30;
    let sent = with_own(settings(), &finals(), &[GameField::FrameRate], &own);
    let ring = Arc::clone(harness.control.holder_run().live.as_ref().unwrap().ring());
    take_sent(&mut harness.control, &sent);

    assert_eq!(harness.stages().starts(&finals()), 1, "the pipeline restarted");
    let live = harness.control.holder_run().live.as_ref().expect("a pipeline runs");
    assert!(!Arc::ptr_eq(&ring, live.ring()), "on a new ring");
    assert_eq!(harness.failures(), []);
    assert_eq!(harness.control.holder_run().settings.recording.frame_rate, 30);
    harness.end();
}

/// Each run is built on its own game's settings: CS2 keeps its replay buffer off
/// and its own clip length while THE FINALS beside it buffers on the all-games values, and when
/// the capture goes to CS2 no pipeline starts and THE FINALS' buffer parks; when CS2 ends, THE
/// FINALS takes the capture back and its parked buffer resumes on its own settings.
#[test]
fn each_run_is_built_on_its_own_games_settings() {
    let _watchdog = Watchdog::new("settings of each run", Duration::from_secs(60));
    let cs2 = GameId::new("cs2");
    let mut all_games = settings();
    all_games.recording.buffer_with_game = true;
    let mut own = all_games.clone();
    own.recording.buffer_with_game = false;
    own.recording.clip_length = secs(15);
    own.recording.rate_control = RateControl::Quality(22);
    let fields = [GameField::BufferWithGame, GameField::ClipLength, GameField::RateControl];
    let sent = with_own(all_games.clone(), &cs2, &fields, &own);
    let mut harness = Harness::with_runs("settings-game", Scope::default(), sent.clone());
    harness.see(&finals(), 1);
    harness.see(&cs2, 2);
    assert_eq!(harness.run(&finals()).settings.recording, all_games.recording);
    assert!(harness.run(&finals()).live.is_some(), "THE FINALS holds the capture and buffers");
    let theirs = &harness.run(&cs2).settings.recording;
    assert_eq!((theirs, theirs.clip_length), (&sent.recording_for(&cs2), secs(15)));
    assert!(!harness.run(&cs2).session.pipeline_runs(), "its replay buffer waits for the user");

    harness.focus(Some(&cs2));
    harness.run_to(at(1));
    assert_eq!(harness.holder(), Some(&cs2));
    assert_eq!(harness.stages().starts(&cs2), 0, "no pipeline start is tried");
    let parked =
        harness.run(&finals()).live.as_ref().and_then(super::super::live::Live::parked_since);
    assert!(parked.is_some(), "THE FINALS let the capture go and parked its buffer");

    harness.gone(&cs2);
    assert_eq!(harness.holder(), Some(&finals()));
    let live = harness.run(&finals()).live.as_ref().expect("THE FINALS' buffer");
    assert_eq!(live.parked_since(), None, "its buffer resumes with it");
    assert_eq!(harness.stages().starts(&finals()), 1, "the same buffer");
    assert_eq!(harness.run(&finals()).settings.recording, all_games.recording);
    assert_eq!(harness.failures(), []);
    harness.end();
}

#[test]
fn a_clip_takes_its_games_clip_length_and_names_the_bitrate_it_was_made_with() {
    let _watchdog = Watchdog::new("clip settings of a game", Duration::from_secs(60));
    let mut own = settings();
    own.recording.clip_length = secs(10);
    own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(30));
    let fields = [GameField::ClipLength, GameField::RateControl];
    let mut harness = Harness::session(
        "settings-clip",
        "the-finals",
        with_own(settings(), &finals(), &fields, &own),
    );
    harness.stream();
    let save = |harness: &mut Harness, secs: i64| {
        harness.run_to(at(secs));
        let command = PipelineCommand::SaveClip { length: None, at: at(secs) };
        harness.control.handle(ControlMessage::Command(command));
    };
    save(&mut harness, 100);

    // A lower bitrate at 100 s, taken live: the clip at 105 s starts before it, the one at 120 s
    // after it.
    own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(10));
    let sent = with_own(settings(), &finals(), &fields, &own);
    take_sent(&mut harness.control, &sent);
    assert!(harness.control.holder_run().live.is_some(), "the pipeline stays");
    save(&mut harness, 105);
    save(&mut harness, 120);

    let clips = harness.manual_clips(3);
    for clip in &clips {
        assert!(near(clip.duration, secs(10)), "the game's clip length: {}", clip.duration);
    }
    assert_eq!(clips[0].video.bitrate, Bitrate::from_mbps(30));
    // 64 bytes a frame: the file's own average.
    let measured = clips[1].video.bitrate.as_bps();
    assert!((1..1_000_000).contains(&measured), "measured over the change: {measured}");
    assert_eq!(clips[2].video.bitrate, Bitrate::from_mbps(10));
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// Module doc, The trigger policy: the policy judges by the rule table of the run's game in the
/// run's settings (`Run::settings`). Another game's rules change nothing for it; its own do,
/// from the next event on.
#[test]
fn new_rules_of_the_runs_game_reach_the_policy_and_another_games_do_not() {
    let _watchdog = Watchdog::new("rules of the run's game", Duration::from_secs(60));
    let mut harness = Harness::session("settings-rules", "the-finals", settings());
    harness.stream();
    let without_multi_kill = |game: &str| {
        let mut sent = settings();
        edit_rules(&mut sent, game, |rules| {
            rules.target_mut("multi_kill").expect("the game declares it").enabled = false;
        });
        sent
    };
    let kill = declared("the-finals", "kill");

    take_sent(&mut harness.control, &without_multi_kill("cs2"));
    harness.detect(kill, 20);
    harness.detect(kill, 21);
    harness.run_to(at(130));
    assert_eq!(harness.auto_clips(1).len(), 1, "CS2's rules are not this run's");

    take_sent(&mut harness.control, &without_multi_kill("the-finals"));
    harness.detect(kill, 140);
    harness.detect(kill, 141);
    harness.run_to(at(260));
    let stats = harness.control.holder_run().policy.stats();
    assert_eq!((stats.requests, stats.markers), (0, 2), "its Multi-kill is off: markers only");
    assert_eq!(harness.saved().len(), 1, "no second clip");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// Loads the settings fixture `name` of `bsp-store` as the recorder does, from the settings file
/// of a config folder, here a temp folder of the test `case`. Returns the settings and the text
/// of the file after the next save, which loads as the same settings again.
fn load_fixture(case: &str, name: &str) -> (Settings, String) {
    let root =
        std::env::temp_dir().join(format!("bsp-engine-settings-{}-{case}", std::process::id()));
    let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
    let file = paths.settings_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let fixtures =
        Path::new(&std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
            .join("../bsp-store/tests/fixtures");
    std::fs::copy(fixtures.join(name), &file).unwrap();
    let loaded = settings_file::load(&paths);
    assert_eq!(loaded.note, None, "{name}: no section falls back");
    settings_file::save(&paths, &loaded.settings).unwrap();
    let saved = std::fs::read_to_string(&file).unwrap();
    let again = settings_file::load(&paths).settings;
    assert_eq!(again, loaded.settings, "{name}: the saved file loads as the same settings");
    std::fs::remove_dir_all(root).unwrap();
    (loaded.settings, saved)
}

fn registered(game: &str) -> &'static Game {
    bsp_games::by_id(&GameId::new(game)).unwrap_or_else(|| panic!("{game} is a registered game"))
}

/// The rule table of the registered game `game` by `settings`.
fn table_of(settings: &Settings, game: &str) -> RuleTable {
    let game = registered(game);
    settings.auto_clips.rules_for(&game.game_id(), game.events)
}

/// What version 2 gave one game of `settings_v2.json`: its own entry of the file, or the file's
/// global level for a game without one. A rule that is not named was version 2's shipped one.
struct Version2 {
    game: &'static str,
    /// The rules that differed from the shipped ones: id, on, seconds before, seconds after.
    rules: &'static [(&'static str, bool, i64, i64)],
    /// The multi-kill tiers of a round.
    tiers: &'static [u32],
    /// The least kills of a fight.
    least: u32,
    /// The pause between clips, in seconds.
    cooldown: i64,
}

const EVERY_TIER: &[u32] = &[2, 3, 4, 5];

/// A game without an entry in `settings_v2.json`, which followed the file's global level:
/// assists on, at least three kills in a fight and 30 s between clips (and the bookmark on with
/// 25 s before it, a rule the step drops).
const fn on_the_global_level(game: &'static str) -> Version2 {
    Version2 { game, rules: &[("assist", true, 8, 3)], tiers: EVERY_TIER, least: 3, cooldown: 30 }
}

/// The games of `settings_v2.json`: the four with an entry and the four others of the seven
/// games version 2 shipped with sources.
const VERSION_2: [Version2; 8] = [
    // Deaths on and the tiers 3K to Ace.
    Version2 {
        game: "cs2",
        rules: &[("death", true, 10, 3)],
        tiers: &[3, 4, 5],
        least: 2,
        cooldown: 30,
    },
    on_the_global_level("the-finals"),
    // Kill on, Headshot off.
    Version2 {
        game: "battlefield-6",
        rules: &[("kill", true, 10, 3)],
        tiers: EVERY_TIER,
        least: 3,
        cooldown: 30,
    },
    // Only the bookmark on, a rule the step drops; the game has no sources, so no kind.
    Version2 {
        game: "fortnite",
        rules: &[("multi_kill", false, 12, 4), ("highscore", false, 5, 6)],
        tiers: EVERY_TIER,
        least: 2,
        cooldown: 0,
    },
    on_the_global_level("league-of-legends"),
    // Every value as shipped, no pause between clips under the global 30 s.
    Version2 { game: "dota-2", rules: &[], tiers: EVERY_TIER, least: 2, cooldown: 0 },
    on_the_global_level("kovaaks"),
    on_the_global_level("aimlab"),
];

/// The step from version 2 changes no rule (`auto_clips::file`, The step from version 2): each
/// game of the fixture, with an entry or on the file's global level, resolves to the rule set
/// version 2 gave it, over the kinds the game declares.
#[test]
fn every_game_of_a_version_2_file_resolves_to_the_rules_version_2_gave_it() {
    let (settings, saved) = load_fixture("v2", "settings_v2.json");
    for row in &VERSION_2 {
        let (game, table) = (row.game, table_of(&settings, row.game));
        assert_eq!(table.targets().len(), registered(game).events.len(), "{game}: targets");
        for target in table.targets() {
            let id = target.def.id;
            let named = row.rules.iter().find(|rule| rule.0 == id);
            let before = match named {
                Some(&(_, on, pre_secs, post_secs)) => ClipDefault::new(on, pre_secs, post_secs),
                None => version_2_target(id).unwrap_or_else(|| panic!("{game}: {id} is new")),
            };
            let now = ClipDefault {
                enabled: target.enabled,
                pre_roll: target.pre_roll,
                post_roll: target.post_roll,
            };
            assert_eq!(now, before, "{game}: the target of {id}");
            let Some(streak) = &target.streak else { continue };
            let declared = |tier: &u32| streak.declared.contains(tier);
            let tiers: Vec<u32> = row.tiers.iter().copied().filter(declared).collect();
            assert_eq!(streak.tiers(), tiers, "{game}: the tiers of {id}");
            assert_eq!(streak.least, row.least, "{game}: the least count of {id}");
        }
        let grouping = (table.fight_span, table.watch, table.cooldown, table.daily_budget);
        let before = (secs(90), secs(30), secs(row.cooldown), ByteSize::from_gib(100));
        assert_eq!(grouping, before, "{game}: fight span, watch, pause, per day");
    }

    // What is no rule stays as the file had it.
    let auto = &settings.auto_clips;
    assert!(auto.verdict_labels, "the switch");
    assert_eq!(auto.disabled_games, [GameId::new("dota-2")]);
    let integrations = &settings.integrations;
    assert_eq!(integrations.installed, BTreeSet::from([GameId::new("cs2")]));
    assert_eq!(integrations.gsi_port, 52_318);
    let cs2 = integrations.games.get(&GameId::new("cs2")).expect("CS2's choices");
    assert_eq!(cs2.modes.get("deathmatch"), Some(&true), "the match modes");

    // Only what differs from version 2's shipped values is a choice. Dota 2's entry held the
    // shipped values, so nothing is left of it; Fortnite keeps ids it does not declare, but not
    // the bookmark's, which no game declares.
    assert!(!auto.has_own_rules(&GameId::new("dota-2")), "an entry of shipped values goes");
    let fortnite = auto.games.get(&GameId::new("fortnite")).expect("Fortnite's choices");
    let ids: Vec<&str> = fortnite.events.keys().map(String::as_str).collect();
    assert_eq!(ids, ["highscore", "multi_kill"], "undeclared ids stay in the file");
    for old in ["\"rules\"", "\"multi_kill\": [", "fight_kills", "clutch"] {
        assert!(!saved.contains(old), "the saved file holds no {old}: {saved}");
    }
    assert!(saved.contains("\"events\""), "but each game's choices: {saved}");
}

/// A headshot of `game`'s own kind, as its detector sends one at `secs`.
fn headshot(game: &'static Game, secs: i64) -> Event {
    let kind = game.event("headshot").expect("the game declares headshots");
    Event::new(kind, at(secs), EventSource::Detector)
}

/// Change 1 of the step: the switches load as they were, Kill on and Headshot off,
/// and mean more than they did. A headshot counts as a kill, so it now makes a clip with the
/// Kill row's seconds; version 2 took a headshot only by the Headshot row, and one alone was
/// no multi-kill either.
#[test]
fn with_kill_on_and_headshot_off_a_headshot_now_makes_a_clip() {
    let (settings, _) = load_fixture("change-1", "settings_v2.json");
    let table = table_of(&settings, "battlefield-6");
    let on = |id: &str| table.target(id).is_some_and(|target| target.enabled);
    assert!(on("kill") && !on("headshot"), "battlefield-6: the switches as version 2 held them");

    let clip_of_a_headshot = |game: &str| {
        let game = registered(game);
        let mut policy = TriggerPolicy::new(&settings.auto_clips, secs(120));
        policy.set_game(Some((game.game_id(), game.events)));
        policy.on_event(&headshot(game, 100));
        policy.poll(at(400)).map(|request| (request.start, request.end))
    };
    let clip = clip_of_a_headshot("battlefield-6");
    assert_eq!(clip, Some((at(90), at(103))), "battlefield-6, change 1: the Kill row's clip");
    assert_eq!(clip_of_a_headshot("cs2"), None, "cs2: Kill and Headshot off, so none as before");
}

/// Change 6 of the step: a game with neither sources nor an entry followed the file's global
/// rule set (here 30 s between clips and the bookmark on) and now follows the shipped values,
/// since nothing is left between a game and what ships; the shipped values hold no target at
/// all, since the bookmark only marks.
#[test]
fn a_game_without_sources_or_an_entry_follows_the_shipped_values_not_the_old_global_level() {
    let (settings, _) = load_fixture("change-6", "settings_v2.json");
    let auto = &settings.auto_clips;
    for id in ["pubg", "a-detected-game"] {
        let game = GameId::new(id);
        let events = bsp_games::by_id(&game).map_or(&[][..], |game| game.events);
        assert!(events.is_empty() && !auto.has_own_rules(&game), "{id}: no sources, no entry");
        let table = auto.rules_for(&game, events);
        assert_eq!(table, RuleTable::shipped(&[]), "{id}, change 6: the shipped values");
        assert!(table.targets().is_empty(), "{id}: no target, the bookmark neither");
        assert_eq!(table.cooldown, secs(0), "{id}, change 6: not the global level's");
    }
}

/// The seven games version 2 shipped with sources (`auto_clips::file`, `V2_GAMES`).
const VERSION_2_GAMES: [&str; 7] =
    ["aimlab", "battlefield-6", "cs2", "dota-2", "kovaaks", "league-of-legends", "the-finals"];

/// A version 2 file without `games` whose global level has Kill on with 15 s before it: each
/// of the seven games version 2 shipped with sources followed it and keeps it as its own choice,
/// and every other game follows what ships.
#[test]
fn a_version_2_file_without_games_gives_its_global_rule_to_the_games_that_followed_it() {
    let (settings, saved) = load_fixture("v2-global", "settings_v2_global.json");
    let auto = &settings.auto_clips;
    let entries: Vec<&str> = auto.games.keys().map(GameId::as_str).collect();
    assert_eq!(entries, VERSION_2_GAMES, "an entry per game that followed the global level");
    for game in bsp_games::GAMES {
        let mut before = RuleTable::shipped(game.events);
        let followed = VERSION_2_GAMES.contains(&game.id);
        if let Some(kill) = before.target_mut("kill").filter(|_| followed) {
            kill.enabled = true;
            kill.pre_roll = secs(15);
        }
        let table = auto.rules_for(&game.game_id(), game.events);
        assert_eq!(table, before, "{}: the shipped rules and the global Kill rule", game.id);
    }
    assert!(table_of(&settings, "cs2").target("kill").is_some_and(|kill| kill.enabled));
    assert!(!saved.contains("\"rules\""), "the global level leaves the file: {saved}");
}

/// The version 1 fixture (`settings_v1.json`: one global rule, deaths on, and 10 GB a day)
/// still loads: every game that had sources clips its deaths alone and keeps the 10 GB.
#[test]
fn the_version_1_fixture_still_loads_with_its_deaths_and_its_auto_clips_per_day() {
    let (settings, _) = load_fixture("v1", "settings_v1.json");
    let on = |game: &str| -> Vec<&'static str> {
        let table = table_of(&settings, game);
        table.targets().iter().filter(|target| target.enabled).map(|target| target.def.id).collect()
    };
    assert_eq!(on("cs2"), ["death"], "cs2: deaths alone, as the file had them");
    assert_eq!(on("league-of-legends"), ["death"], "league-of-legends");
    assert_eq!(on("the-finals"), [""; 0], "the-finals declares no death");
    assert_eq!(on("kovaaks"), ["highscore"], "kovaaks: a target added after version 1");
    for game in VERSION_2_GAMES {
        let budget = settings.auto_clips.daily_budget(&GameId::new(game));
        assert_eq!(budget, ByteSize::from_gib(10), "{game}: auto clips per day");
    }
    assert_eq!(settings.auto_clips.disabled_games, [GameId::new("valorant")]);
}
