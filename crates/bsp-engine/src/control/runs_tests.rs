//! Several games at once on the control thread (rule `testing`,
//! engine level): two runs made by the watcher's sightings, the capture handed between them by a
//! scripted focus (`Scope::with_focus`), each pipeline a test stage on a ring the clock fills
//! (`Scope::with_test_stages`), through the real control and disk paths of the detector tests'
//! harness (`detect_tests`). No test reads the foreground, opens a device or reads a stats folder
//! of the user's.
//!
//! - Events go to the run of the game their source names: a push payload of a game that does not
//!   hold the capture makes no clip and one log line, and once it holds the capture its payload
//!   makes its clip under its own name and folder; a stats update that arrives after the focus
//!   left its game reaches that game's policy; a detector event queued before the focus moved
//!   reaches its own game's policy, not the new holder's.
//! - Each run clips by its own game's rule table and seconds.
//! - A game that exits while the other holds the capture leaves that run untouched.
//! - A third game ends the run that held the capture least recently, never the holder's; that
//!   game waits, its retargets end nothing, and it gets its run back when the user switches to
//!   it or a game exits.
//! - One game moment is one marker for each source with two runs.
//! - The status names every run, the holder first, and publishes a change of the list at once.

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_events::stats_files::StatsUpdate;
use bsp_model::clip::ClipKind;
use bsp_model::control::RunningGame;
use bsp_model::event::EventSource;
use bsp_model::game::GameId;
use bsp_model::settings::Settings;
use bsp_model::time::{Clock, TimeSpan};
use bsp_testkit::Watchdog;

use super::detect_tests::{Harness, KILL, at, detected, edit_rules, moments, near, settings};
use super::push_tests::{cs2, installed, post};
use super::stats_tests::{highscore, post as post_stats, watch};
use super::{Scope, clips};
use crate::test_kinds::declared;

fn finals() -> GameId {
    GameId::new("the-finals")
}

fn cs2_id() -> GameId {
    GameId::new("cs2")
}

/// The log lines of the code a test runs under [`Lines::capture`], on the test's thread.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Lines {
    /// Runs `step` with its log lines kept here.
    fn capture<T>(&self, step: impl FnOnce() -> T) -> T {
        let lines = self.clone();
        let subscriber =
            tracing_subscriber::fmt().with_ansi(false).with_writer(move || lines.clone()).finish();
        tracing::subscriber::with_default(subscriber, step)
    }

    /// How many lines hold every one of `texts`.
    fn count(&self, texts: &[&str]) -> usize {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let all = |line: &&str| texts.iter().all(|text| line.contains(text));
        String::from_utf8_lossy(&bytes).lines().filter(all).count()
    }
}

/// Puts `game` in front and runs the control thread until its run holds the capture.
fn hand_to(harness: &mut Harness, game: &GameId, secs: i64) {
    harness.focus(Some(game));
    harness.run_to(at(secs));
    assert_eq!(harness.holder(), Some(game), "the capture followed the focus");
}

/// The recent events of the run of `game` up to `secs`.
fn recent(harness: &Harness, game: &GameId, secs: i64) -> usize {
    harness.run(game).events.within(at(0), at(secs)).count()
}

/// A CS2 round with kills at `first` and `first + 2` seconds, decided 2 s later; the next
/// freeze time 2 s after that ends it (`push_tests`).
fn cs2_round(harness: &mut Harness, first: i64) {
    post(harness, cs2("live", 0), first - 10);
    post(harness, cs2("live", 1), first);
    post(harness, cs2("live", 2), first + 2);
    post(harness, cs2("over", 2), first + 4);
    post(harness, cs2("freezetime", 0), first + 6);
}

/// THE FINALS holds the capture: CS2's round makes no clip and one line that names it, the
/// kind and that it is not on screen. Once CS2 holds the capture its next round makes its clip,
/// under its name and in its own clips folder.
#[test]
fn a_push_payload_of_the_game_behind_makes_no_clip_and_in_front_its_own_clip() {
    let _watchdog = Watchdog::new("push of two runs", Duration::from_secs(60));
    let mut harness = Harness::with_runs("runs-push", Scope::default(), installed(&["cs2"]));
    harness.see(&finals(), 1);
    harness.see(&cs2_id(), 2);
    assert_eq!(harness.holder(), Some(&finals()), "the first game holds the capture");
    let lines = Lines::default();
    lines.capture(|| {
        post(&mut harness, cs2("freezetime", 0), 5);
        cs2_round(&mut harness, 20);
        harness.run_to(at(30));
    });
    assert_eq!(harness.run(&cs2_id()).policy.stats().requests, 1, "CS2's policy made its clip");
    assert_eq!(lines.count(&["auto clip was skipped"]), 1, "one line");
    assert_eq!(lines.count(&["Counter-Strike 2", "not on screen"]), 1, "naming the game");
    assert!(harness.saved_files().is_empty(), "no clip");
    assert_eq!(harness.failures(), []);

    hand_to(&mut harness, &cs2_id(), 32);
    let parked = harness.run(&finals()).live.as_ref().and_then(super::live::Live::parked_since);
    assert!(parked.is_some(), "THE FINALS let the capture go and parked its buffer");
    cs2_round(&mut harness, 50);
    harness.run_to(at(60));
    let clips = harness.auto_clips(1);
    assert_eq!((clips[0].game.as_str(), clips[0].game_name.as_str()), ("cs2", "Counter-Strike 2"));
    // 12 s before the first kill, 4 s after the second: 38 s to 56 s.
    assert!(near(clips[0].duration, TimeSpan::from_secs(18)), "{}", clips[0].duration);
    let folder = harness.control.paths.game_dir(&cs2_id()).unwrap();
    let saved = harness.saved_files();
    assert_eq!(saved[0].parent(), Some(folder.as_path()), "CS2's own clips folder");
    harness.end();
}

/// KovaaK's highscore whose file is read after the user tabbed back to THE FINALS goes to
/// KovaaK's run, never to the holder's.
#[test]
fn a_stats_update_after_the_focus_left_its_game_reaches_that_games_policy() {
    let _watchdog = Watchdog::new("stats of two runs", Duration::from_secs(60));
    let kovaaks = GameId::new("kovaaks");
    let folder = std::env::temp_dir().join(format!("bsp-engine-runs-stats-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut harness = Harness::with_runs("runs-stats", Scope::default(), settings());
    harness.see(&finals(), 1);
    // The watch of a folder of the test's own, before KovaaK's run follows it.
    watch(&mut harness, "kovaaks", &folder);
    harness.see(&kovaaks, 2);
    hand_to(&mut harness, &kovaaks, 2);
    post_stats(&mut harness, StatsUpdate::Watching(kovaaks.clone()), 3);
    hand_to(&mut harness, &finals(), 100);
    // The run ended at 99 s; its file was read at 101 s, with THE FINALS in front.
    post_stats(&mut harness, highscore(99), 101);
    harness.run_to(at(120));
    assert_eq!(recent(&harness, &kovaaks, 120), 1, "KovaaK's highscore");
    assert_eq!(harness.run(&kovaaks).policy.stats().requests, 1, "its policy judged it");
    assert_eq!(recent(&harness, &finals(), 120), 0, "nothing for the holder");
    assert_eq!(harness.failures(), []);
    harness.control.stats.stop();
    harness.end();
    std::fs::remove_dir_all(folder).unwrap();
}

/// THE FINALS' detector saw a kill just before the user tabbed to Battlefield 6, which runs a
/// detector too; the event, still in the channel, goes to THE FINALS' run by the game it names.
#[test]
fn a_detector_event_queued_before_the_focus_moved_reaches_its_own_game() {
    let _watchdog = Watchdog::new("detector of two runs", Duration::from_secs(60));
    let battlefield = GameId::new("battlefield-6");
    let mut harness = Harness::with_runs("runs-detector", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield, 2);
    harness.run_to(at(10));
    let queued = detected(&finals(), declared("the-finals", KILL), 10);
    hand_to(&mut harness, &battlefield, 12);
    harness.control.handle(queued);
    assert_eq!(recent(&harness, &finals(), 20), 1, "THE FINALS' kill");
    assert_eq!(recent(&harness, &battlefield, 20), 0, "not the holder's");
    // The kill's fight ends 90 s on: THE FINALS' policy decides it.
    harness.run_to(at(130));
    let theirs = harness.run(&finals()).policy.stats();
    assert_eq!(theirs.requests + theirs.no_target, 1, "THE FINALS' policy took it: {theirs:?}");
    let stats = harness.run(&battlefield).policy.stats();
    assert_eq!((stats.requests, stats.markers, stats.merged, stats.no_target), (0, 0, 0, 0));
    harness.end();
}

/// The settings with only the Kill row on for `game`, `before` and `after` seconds around it,
/// and each kill a fight of its own.
fn only_kill(settings: &mut Settings, game: &str, before: i64, after: i64) {
    edit_rules(settings, game, |rules| {
        rules.fight_span = TimeSpan::ZERO;
        rules.watch = TimeSpan::ZERO;
        rules.cooldown = TimeSpan::ZERO;
        for target in rules.targets_mut() {
            target.enabled = target.def.id == KILL;
        }
        let kill = rules.target_mut(KILL).expect("the game declares kills");
        kill.pre_roll = TimeSpan::from_secs(before);
        kill.post_roll = TimeSpan::from_secs(after);
    });
}

/// THE FINALS and Battlefield 6 each make their kill's clip by their own Kill row.
#[test]
fn each_runs_clip_window_takes_its_own_games_rules_and_seconds() {
    let _watchdog = Watchdog::new("rules of two runs", Duration::from_secs(60));
    let battlefield = GameId::new("battlefield-6");
    let mut sent = settings();
    only_kill(&mut sent, "the-finals", 3, 1);
    only_kill(&mut sent, "battlefield-6", 7, 2);
    let mut harness = Harness::with_runs("runs-rules", Scope::default(), sent);
    harness.see(&finals(), 1);
    harness.see(&battlefield, 2);
    harness.detect(declared("the-finals", KILL), 20);
    harness.run_to(at(30));
    hand_to(&mut harness, &battlefield, 32);
    harness.detect(declared("battlefield-6", KILL), 50);
    harness.run_to(at(60));
    let clips = harness.auto_clips(2);
    let made: Vec<(&str, TimeSpan)> =
        clips.iter().map(|clip| (clip.game.as_str(), clip.duration)).collect();
    assert_eq!(made.len(), 2, "{made:?}");
    assert_eq!(made[0].0, "the-finals");
    assert!(near(made[0].1, TimeSpan::from_secs(4)), "3 s before, 1 s after: {made:?}");
    assert_eq!(made[1].0, "battlefield-6");
    assert!(near(made[1].1, TimeSpan::from_secs(9)), "7 s before, 2 s after: {made:?}");
    harness.end();
}

/// THE FINALS exits while CS2 holds the capture: CS2's pipeline, ring and session stay as they
/// were.
#[test]
fn a_game_that_exits_while_the_other_holds_the_capture_leaves_it_untouched() {
    let _watchdog = Watchdog::new("exit beside the holder", Duration::from_secs(60));
    let mut harness = Harness::with_runs("runs-exit", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&cs2_id(), 2);
    hand_to(&mut harness, &cs2_id(), 2);
    let ring = Arc::clone(harness.run(&cs2_id()).live.as_ref().unwrap().ring());
    harness.gone(&finals());
    harness.run_to(at(4));
    assert_eq!(harness.holder(), Some(&cs2_id()));
    assert_eq!(harness.control.runs.len(), 1, "THE FINALS' run ended");
    let live = harness.run(&cs2_id()).live.as_ref().expect("CS2's pipeline runs");
    assert!(Arc::ptr_eq(&ring, live.ring()), "on the same ring");
    assert_eq!(harness.stages().starts(&cs2_id()), 1, "started once");
    assert!(harness.run(&cs2_id()).session.buffering());
    let status = harness.control.shared.status.lock().unwrap().clone();
    let published: Vec<&GameId> = status.running.iter().map(|run| &run.game).collect();
    assert_eq!(published, [&cs2_id()], "the status names one run");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// The running games as the status last named them.
fn published(harness: &Harness) -> Vec<RunningGame> {
    harness.control.shared.status.lock().unwrap().running.clone()
}

/// The status names every run, the holder first: a second game that arrives behind the
/// holder is one `StatusChanged` with the holder's state unchanged, ticks with nothing new are
/// none, a hand-over puts the new holder first and parks the other, and a parked run whose
/// buffer was released after its length no longer buffers.
#[test]
fn the_status_names_every_running_game_the_holder_first() {
    let _watchdog = Watchdog::new("status of two runs", Duration::from_secs(60));
    let mut harness = Harness::with_runs("runs-status", Scope::default(), settings());
    let entry = |game: GameId, pid, buffering, parked| RunningGame { game, pid, buffering, parked };
    harness.see(&finals(), 1);
    harness.run_to(at(2));
    let state = harness.control.shared.status.lock().unwrap().state.clone();
    let before = harness.status_changes();
    harness.see(&cs2_id(), 2);
    harness.run_to(at(4));
    assert_eq!(harness.status_changes() - before, 1, "the second game is one change");
    assert_eq!(harness.control.shared.status.lock().unwrap().state, state, "the holder's state");
    // CS2's pipeline starts when it first takes the capture: no buffer yet.
    let expected = [entry(finals(), 1, true, false), entry(cs2_id(), 2, false, true)];
    assert_eq!(published(&harness), expected);
    let before = harness.status_changes();
    harness.run_to(at(8));
    assert_eq!(harness.status_changes() - before, 0, "nothing new, no change");

    hand_to(&mut harness, &cs2_id(), 10);
    let expected = [entry(cs2_id(), 2, true, false), entry(finals(), 1, true, true)];
    assert_eq!(published(&harness), expected, "the new holder first, the other parked");
    let length = harness.run(&finals()).settings.recording.replay_buffer;
    harness.run_to(at(12) + length);
    assert!(harness.run(&finals()).live.is_none(), "THE FINALS' buffer was released");
    let expected = [entry(cs2_id(), 2, true, false), entry(finals(), 1, false, true)];
    assert_eq!(published(&harness), expected, "a released buffer is no buffer");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// The games of the runs, in the order they began.
fn runs(harness: &Harness) -> Vec<GameId> {
    harness.control.runs.iter().map(|run| run.game().clone()).collect()
}

/// The games waiting for a run (`Control::waiting`).
fn waiting(harness: &Harness) -> Vec<GameId> {
    harness.control.waiting.iter().map(|sighting| sighting.game.clone()).collect()
}

/// A third game ends the run that never held the capture, never the holder's; that game waits.
/// Its retarget ends nothing. When the user switches to it, it gets its run and the capture,
/// and the run that held least recently waits in its place; once a game exits, the waiting one
/// gets its run again.
#[test]
fn a_waiting_game_gets_its_run_by_the_focus_or_by_room_and_its_retarget_ends_nothing() {
    let _watchdog = Watchdog::new("a third game", Duration::from_secs(60));
    let battlefield = GameId::new("battlefield-6");
    let mut harness = Harness::with_runs("runs-third", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&cs2_id(), 2);
    harness.see(&battlefield, 3);
    assert_eq!(
        runs(&harness),
        [finals(), battlefield.clone()],
        "CS2 never held the capture: its run ended"
    );
    assert_eq!(harness.holder(), Some(&finals()));
    assert_eq!(waiting(&harness), [cs2_id()]);

    harness.see(&cs2_id(), 4);
    harness.run_to(at(1));
    assert_eq!(
        runs(&harness),
        [finals(), battlefield.clone()],
        "a waiting game's retarget ends no run"
    );
    assert_eq!(waiting(&harness), [cs2_id()]);

    hand_to(&mut harness, &cs2_id(), 3);
    assert_eq!(harness.run(&cs2_id()).sighting.pid, 4, "on its latest sighting");
    assert_eq!(harness.stages().starts(&cs2_id()), 1, "its pipeline runs");
    assert!(harness.control.run_of(&finals()).is_some(), "the previous holder keeps its run");
    assert_eq!(
        waiting(&harness),
        std::slice::from_ref(&battlefield),
        "it held the capture least recently"
    );

    harness.gone(&finals());
    assert!(harness.control.run_of(&battlefield).is_some(), "room: Battlefield 6's run again");
    assert_eq!(waiting(&harness), [] as [GameId; 0], "nobody waits");
    assert_eq!(harness.holder(), Some(&cs2_id()), "the holder stays");
    assert_eq!(harness.stages().starts(&cs2_id()), 1, "untouched");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// One game moment is one marker with two runs: THE FINALS' detected kill and CS2's
/// pushed kill each mark their own game's clip once.
#[test]
fn each_sources_game_moment_is_one_marker_with_two_runs() {
    let _watchdog = Watchdog::new("moments of two runs", Duration::from_secs(60));
    let mut harness = Harness::with_runs("runs-moments", Scope::default(), installed(&["cs2"]));
    harness.see(&finals(), 1);
    harness.see(&cs2_id(), 2);
    harness.detect(declared("the-finals", KILL), 20);
    harness.run_to(at(25));
    let thirty = Some(TimeSpan::from_secs(30));
    clips::save_manual(&mut harness.control, thirty, at(25)).unwrap();
    hand_to(&mut harness, &cs2_id(), 27);
    post(&mut harness, cs2("freezetime", 0), 28);
    post(&mut harness, cs2("live", 0), 30);
    post(&mut harness, cs2("live", 1), 40);
    harness.run_to(at(45));
    let fifteen = Some(TimeSpan::from_secs(15));
    let now = harness.control.clock.now();
    clips::save_manual(&mut harness.control, fifteen, now).unwrap();
    let clips = harness.manual_clips(2);
    for (clip, game) in clips.iter().zip(["the-finals", "cs2"]) {
        assert_eq!(clip.game.as_str(), game);
        assert_eq!(moments(clip), [KILL], "{game}");
        let sources: Vec<EventSource> = clip.markers.iter().map(|marker| marker.source).collect();
        assert_eq!(sources.len(), 1, "{game}: {sources:?}");
    }
    assert_eq!(clips.iter().filter(|clip| clip.kind == ClipKind::Manual).count(), 2);
    harness.end();
}
