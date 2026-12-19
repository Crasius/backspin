//! A match report on the control thread (rule `testing`, engine level): a synthetic match of a
//! test game, stated as the facts a log source states (`super::super::run::facts`), and a fetch
//! of the test's own whose query is its script, run by the real fetch thread, through the real
//! control and disk paths (the harness of `detect_tests`). The ring is the harness's stream: 60
//! fps from time zero, the last two minutes kept. No file of a provider is read and nothing is
//! dialled: the test game's fetch touches no I/O.
//!
//! The match starts at 10 s. Round `n` has two kills, at `15 + 20 n` and `18 + 20 n` seconds;
//! the log times its end at `28 + 20 n`, one second (the game's `anchor_lag`) after the report's
//! moment. The report's zero is the match's start. Two kills are the streak's lowest tier, on by
//! default with 12 s before and 4 s after, so round `n`'s clip is `3 + 20 n` to `22 + 20 n`.

use std::sync::Arc;
use std::time::Duration;

use bsp_integration::{
    Game, LogQuery, MatchMoment, ReportAnchor, ReportError, ReportEvent, ReportFetch,
    ReportFetchDef, ReportIo,
};
use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::event::{BOOKMARK, ClipDefault, EventDef, Mark, Role, Words};
use bsp_model::game::{GameIntegration, ModeDef, SourceState};
use bsp_model::time::WallTime;
use bsp_testkit::Watchdog;

use super::super::detect_tests::{Harness, at, markers, settings};
use super::super::session::Input;
use super::super::{Scope, clips as control_clips};
use super::cut::CUT_AT_ONCE;
use super::*;
use crate::recording::writer::WriterParts;
use crate::recording::{Feeds, RecordingRun};

const fn kind(id: &'static str, one: &'static str, clip: ClipDefault, role: Role) -> EventDef {
    EventDef {
        id,
        words: Words { one, many: one, title: one, hint: None },
        value: None,
        mark: Mark::Plain,
        clip,
        role,
        counts_as: None,
        weight: 0,
    }
}

static MULTI_KILL: EventDef = kind(
    "multi_kill",
    "Multi kill",
    ClipDefault::new(true, 12, 4),
    Role::Streak { of: "kill", tiers: &[2, 3, 4, 5] },
);
static KILL: EventDef = kind("kill", "Kill", ClipDefault::new(false, 10, 3), Role::Moment);

/// The test game's fetch: its query is what the attempt returns.
struct Scripted;

impl ReportFetch for Scripted {
    type Query = Result<MatchReport, ReportError>;

    fn fetch(_io: &mut dyn ReportIo, of: &Self::Query) -> Result<MatchReport, ReportError> {
        of.clone()
    }
}

/// A game no crate ships, with rounds, one mode and a match report of the provider "Acme".
static GAME: Game = Game {
    rounds: true,
    round_ends: &[],
    modes: &[ModeDef {
        key: "ranked",
        label: "Ranked",
        in_a_match: "a ranked match",
        on_by_default: true,
        switch: true,
    }],
    events: &[&MULTI_KILL, &KILL],
    report: Some(ReportDef {
        provider: "Acme",
        hosts: &[],
        loopback_root: None,
        on_by_default: true,
        holds: TimeSpan::from_secs(75 * 60),
        anchor_lag: TimeSpan::from_secs(1),
        fetch: ReportFetchDef::of::<Scripted>(),
    }),
    ..Game::listed("bsp-report-game", "Report Game", &["bsp-report-game.exe"], None)
};
const LABEL: &str = "Report Game match data";
/// The harness's wall clock at its time zero (`detect_tests`).
const WALL_AT_ZERO: i64 = 1_762_500_000_000;

fn game() -> GameId {
    GAME.game_id()
}

fn mode() -> &'static ModeDef {
    &GAME.modes[0]
}

/// A run of the test game that holds the capture and buffers on the streamed ring.
fn harness(name: &str, settings: Settings) -> Harness {
    let mut harness = Harness::session(name, GAME.id, settings);
    harness.control.scope = Scope::default().with_integration(&GAME);
    harness.control.catalog = harness.control.scope.listed();
    control_clips::name_game(&mut harness.control, 0);
    harness.stream();
    harness
}

fn facts(harness: &mut Harness) -> &mut super::super::run::facts::MatchFacts {
    &mut harness.control.runs[0].facts
}

fn state_of(harness: &Harness) -> &RunReport {
    &harness.control.runs[0].report
}

/// One wake of the control thread, a quarter second on.
fn wake(harness: &mut Harness) {
    let now = harness.control.clock.now();
    harness.run_to(now + TimeSpan::from_millis(250));
}

/// The log states a match of `rounds` rounds (module doc) that ends at `10 + 20 rounds`
/// seconds, after which the player is back in the menus.
fn play(harness: &mut Harness, rounds: u32) -> i64 {
    harness.run_to(at(10));
    facts(harness).stated();
    facts(harness).entered(at(10), mode(), Some("match-1"), Some("Harbor"));
    for round in 0..rounds {
        let end = 28 + 20 * i64::from(round);
        harness.run_to(at(end));
        facts(harness).round_ended(round, at(end));
    }
    let end = 10 + 20 * i64::from(rounds);
    harness.run_to(at(end));
    facts(harness).match_ended(at(end));
    facts(harness).left();
    end
}

/// The report of a match of `rounds` rounds (module doc), on its own clock.
fn stated(rounds: u32) -> MatchReport {
    let secs = |secs: i64| TimeSpan::from_secs(secs);
    let kill = |round: u32, at: i64| ReportEvent {
        kind: &KILL,
        at: Some(secs(at + 20 * i64::from(round))),
        round: Some(round),
        value: 0,
    };
    let anchor = |round: u32| ReportAnchor {
        moment: MatchMoment::RoundEnd(round),
        at: secs(17 + 20 * i64::from(round)),
    };
    MatchReport {
        events: (0..rounds).flat_map(|round| [kill(round, 5), kill(round, 8)]).collect(),
        anchors: (0..rounds).map(anchor).collect(),
        ..MatchReport::default()
    }
}

/// The log hands the finished match over at `secs`, and the next wake takes it.
fn hand_over(harness: &mut Harness, script: Result<MatchReport, ReportError>, secs: i64) {
    harness.run_to(at(secs));
    facts(harness).report = Some(LogQuery::new(script));
    wake(harness);
}

/// Blocks on the control channel until the fetch thread's result arrived, with the clock where
/// it is: the arrival is stamped at the moment of the hand-over, however long the thread took.
fn await_arrival(harness: &mut Harness) {
    while state_of(harness).fetch.is_some() {
        harness.take_next();
    }
}

/// Wakes the control thread until the report's cut is done; each wake hands at most two clips
/// to the disk thread and takes their reports ([`Harness::run_to`]). `clips` auto clips are
/// written then.
fn await_cut(harness: &mut Harness, clips: usize) {
    await_arrival(harness);
    while state_of(harness).tally.is_some() {
        let before = harness.saved().len();
        wake(harness);
        let cut = harness.saved().len() - before;
        assert!(cut <= CUT_AT_ONCE, "two jobs at most a wake: {cut}");
    }
    assert_eq!(harness.saved().len(), clips, "the auto clips written");
}

/// The state of the game's match report in the list published last.
fn source_state(harness: &mut Harness) -> Option<SourceState> {
    wake(harness);
    harness.run_to(harness.control.clock.now() + TimeSpan::from_secs(2));
    let lists: Vec<Vec<GameIntegration>> = harness.integration_lists();
    let entry = lists.last()?.iter().find(|entry| entry.game == game())?.clone();
    entry.sources.into_iter().find(|s| s.source == GameSource::MatchReport).map(|s| s.state)
}

/// The ids of a clip's markers, in time order.
fn marked(clip: &Sidecar) -> Vec<&str> {
    markers(clip).into_iter().map(|(id, ..)| id).collect()
}

fn wall(secs: i64) -> WallTime {
    WallTime::from_unix_millis(WALL_AT_ZERO + secs * 1000)
}

/// The holder's long recording from `secs` on, as `clips_tests` starts one: its session records
/// and a writer runs on feeds the test holds.
fn record(harness: &mut Harness, secs: i64, number: u64) -> Feeds {
    harness.run_to(at(secs));
    let toggle = Input::ToggleRecording { at: at(secs) };
    harness.control.holder_run_mut().session.apply(toggle, true, at(secs)).unwrap();
    let control = &harness.control;
    let run = control.holder_run();
    let draft = control.draft(run.game(), &run.settings, ClipKind::Recording);
    let tracks = Arc::clone(run.live.as_ref().expect("the holder's pipeline").specs());
    let paths = control.paths.clone();
    let build = |video, audio, markers| WriterParts {
        video,
        audio,
        specs: tracks,
        draft,
        paths,
        utc_offset_minutes: 0,
        markers,
        rate_changed: Arc::default(),
        facets: Arc::default(),
        input: None,
    };
    let (recording, feeds) = RecordingRun::start(1 << 16, 1 << 16, build, drop).unwrap();
    harness.control.recording = Some((number, recording));
    feeds
}

/// Stops the holder's recording at `secs`: its session buffers again and its writer ends.
fn stop_recording(harness: &mut Harness, feeds: Feeds, secs: i64) {
    harness.run_to(at(secs));
    let toggle = Input::ToggleRecording { at: at(secs) };
    harness.control.holder_run_mut().session.apply(toggle, true, at(secs)).unwrap();
    drop(feeds);
    let (_, recording) = harness.control.recording.take().expect("a running recording");
    recording.join();
}

#[test]
fn a_reported_match_gives_one_clip_a_round_in_order_cut_from_the_ring_at_its_window() {
    let _watchdog = Watchdog::new("report walkthrough", Duration::from_secs(120));
    let mut harness = harness("report-match", settings());
    assert_eq!(source_state(&mut harness), Some(SourceState::Waiting), "before a match");
    let before = harness.control.clock.now();
    assert!(before < at(10), "the status took {before:?}");
    harness.run_to(at(36));
    // A bookmark inside round 1's window: the report does not bring it.
    control_clips::bookmark(&mut harness.control, at(36)).unwrap();
    let ended = play(&mut harness, 4);
    assert_eq!(harness.control.holder_run().policy.stats().requests, 0, "no live source clipped");
    hand_over(&mut harness, Ok(stated(4)), ended + 2);
    assert_eq!(state_of(&harness).fetches, 1);
    await_cut(&mut harness, 4);

    let clips = harness.auto_clips(4);
    for (round, clip) in (0_i64..).zip(&clips) {
        let (start, end) = (3 + 20 * round, 22 + 20 * round);
        assert_eq!(clip.created, wall(end), "round {round}: dated at its window's end");
        let length = clip.duration - TimeSpan::from_secs(end - start);
        assert!(length.abs() < TimeSpan::from_secs(1), "round {round}: {}", clip.duration);
        let kills: Vec<i64> = markers(clip)
            .iter()
            .filter(|(id, ..)| *id == "kill")
            .map(|(_, at, _)| (at.as_hns() + 5_000_000) / 10_000_000)
            .collect();
        assert_eq!(kills, [12, 15], "round {round}: its kills, 12 s and 15 s into the clip");
        assert_eq!((clip.game.clone(), clip.kind), (game(), ClipKind::Auto));
    }
    assert_eq!(marked(&clips[0]), ["kill", "kill"]);
    assert_eq!(marked(&clips[1]), ["kill", BOOKMARK.id, "kill"], "the report's and the bookmark");
    assert_eq!(source_state(&mut harness), Some(SourceState::Receiving), "the last match read");

    // The next match clears the state: waiting through it.
    let next = harness.control.clock.now() + TimeSpan::from_secs(1);
    harness.run_to(next);
    facts(&mut harness).entered(next, mode(), Some("match-2"), Some("Harbor"));
    assert_eq!(source_state(&mut harness), Some(SourceState::Waiting));
    assert_eq!(harness.saved().len(), 4, "and nothing more was cut");
    harness.end();
}

#[test]
fn nothing_is_asked_with_the_switch_off_the_games_auto_clips_off_or_a_mode_kept_off() {
    let _watchdog = Watchdog::new("report off", Duration::from_secs(120));
    let mut switch_off = settings();
    switch_off.integrations.set_report(&game(), false, true);
    let mut game_off = settings();
    game_off.auto_clips.disabled_games.push(game());
    let mut mode_off = settings();
    mode_off.integrations.set_auto_clips_in(&game(), mode(), false);
    let cases = [
        ("report-switch", switch_off, SourceState::Off),
        ("report-game-off", game_off, SourceState::Off),
        ("report-mode-off", mode_off, SourceState::Waiting),
    ];
    for (name, settings, state) in cases {
        let mut harness = harness(name, settings);
        let ended = play(&mut harness, 2);
        hand_over(&mut harness, Ok(stated(2)), ended + 2);
        assert!(facts(&mut harness).report.is_none(), "{name}: the query was taken");
        assert_eq!(state_of(&harness).fetches, 0, "{name}: no fetch started");
        harness.run_to(at(ended + 10));
        assert!(harness.saved().is_empty(), "{name}");
        assert_eq!(source_state(&mut harness), Some(state), "{name}");
        assert!(harness.failures().is_empty(), "{name}");
        harness.end();
    }
}

#[test]
fn a_failed_report_makes_no_clip_one_notice_and_the_sources_problem() {
    let _watchdog = Watchdog::new("report failed", Duration::from_secs(120));
    let no_client = "The Acme client is not running. That match made no auto clips.";
    let no_line_up =
        "Acme's match data did not line up with the recording. That match made no auto clips.";
    // No anchor the log timed and no wall-clock zero: the clocks do not line up.
    let unanchored = MatchReport { anchors: Vec::new(), ..stated(2) };
    let cases = [
        (
            "report-no-client",
            Err(ReportError::Failed("The Acme client is not running".into())),
            no_client,
        ),
        ("report-no-line-up", Ok(unanchored), no_line_up),
    ];
    for (name, script, reason) in cases {
        let mut harness = harness(name, settings());
        let ended = play(&mut harness, 2);
        hand_over(&mut harness, script, ended + 2);
        await_arrival(&mut harness);
        harness.run_to(at(ended + 10));
        assert!(harness.saved().is_empty(), "{name}");
        assert_eq!(harness.failures(), [(LABEL.to_owned(), reason.to_owned())], "{name}");
        let problem = SourceState::Problem { reason: reason.to_owned() };
        assert_eq!(source_state(&mut harness), Some(problem), "{name}");
        assert_eq!(harness.failures().len(), 1, "{name}: said once");
        harness.end();
    }

    let words = |why: NoReport| reason("Acme", &why);
    assert_eq!(
        words(NoReport::NotInTime),
        "Acme's match data did not arrive in time. That match made no auto clips."
    );
    assert_eq!(
        words(NoReport::Refused),
        "Acme refused the request. That match made no auto clips."
    );
    assert_eq!(words(NoReport::Busy), "Acme's servers are busy. That match made no auto clips.");
    let offline = NoReport::Failed("No connection to Acme".to_owned());
    assert_eq!(words(offline), "No connection to Acme. That match made no auto clips.");
}

/// The buffer is the user's two minutes here (a test stage's ring is in memory and holds no
/// match): eight rounds are 160 s, so the first two left it.
#[test]
fn a_round_the_ring_no_longer_holds_is_counted_missed_and_the_others_are_saved() {
    let _watchdog = Watchdog::new("report missed rounds", Duration::from_secs(120));
    let mut harness = harness("report-missed", settings());
    let ended = play(&mut harness, 8);
    hand_over(&mut harness, Ok(stated(8)), ended + 2);
    await_cut(&mut harness, 6);
    harness.run_to(harness.control.clock.now() + TimeSpan::from_secs(2));
    assert_eq!(harness.saved().len(), 6, "rounds 2 to 7");
    let notice = "2 rounds of the last match were no longer in the replay buffer.";
    assert_eq!(harness.failures(), [(LABEL.to_owned(), notice.to_owned())]);
    assert_eq!(source_state(&mut harness), Some(SourceState::Receiving), "a notice, no problem");
    harness.end();
}

/// By time: round 1 lies inside a recording that ended, round 3 inside one that still
/// runs when the report arrives.
#[test]
fn events_in_a_recording_make_no_clip_and_a_running_one_gets_them_as_markers() {
    let _watchdog = Watchdog::new("report recordings", Duration::from_secs(120));
    let mut harness = harness("report-recordings", settings());
    harness.run_to(at(10));
    facts(&mut harness).stated();
    facts(&mut harness).entered(at(10), mode(), Some("match-1"), Some("Harbor"));
    let first = record(&mut harness, 30, 1);
    stop_recording(&mut harness, first, 52);
    let second = record(&mut harness, 70, 2);
    for round in 0..4 {
        facts(&mut harness).round_ended(round, at(28 + 20 * i64::from(round)));
    }
    harness.run_to(at(90));
    facts(&mut harness).match_ended(at(90));
    facts(&mut harness).left();
    let spans: Vec<_> = state_of(&harness).recorded.iter().map(|r| (r.since, r.until)).collect();
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(spans[0].1.is_some() && spans[1].1.is_none(), "{spans:?}");

    hand_over(&mut harness, Ok(stated(4)), 92);
    await_cut(&mut harness, 2);
    let clips = harness.auto_clips(2);
    assert_eq!(clips.iter().map(|clip| clip.created).collect::<Vec<_>>(), [wall(22), wall(62)]);
    let (_, recording) = harness.control.recording.as_ref().expect("the second recording");
    let marks: Vec<_> =
        recording.markers().iter().map(|event| (event.kind.id(), event.time)).collect();
    assert_eq!(marks, [("kill", at(75)), ("kill", at(78))], "round 3 marks the recording");
    assert_eq!(harness.saved().len(), 2, "rounds 0 and 2 alone");
    drop(second);
    harness.end();
}

#[test]
fn the_cut_keeps_two_jobs_with_the_disk_thread_and_a_manual_clip_saves_meanwhile() {
    let _watchdog = Watchdog::new("report pacing", Duration::from_secs(120));
    let mut harness = harness("report-pacing", settings());
    let ended = play(&mut harness, 5);
    hand_over(&mut harness, Ok(stated(5)), ended + 2);
    await_arrival(&mut harness);
    assert_eq!((state_of(&harness).queue.len(), state_of(&harness).cutting.len()), (5, 0));
    // One tick of the report alone, its disk reports not yet taken: two jobs are with the disk
    // thread, and a manual clip finds room in its queue meanwhile.
    let now = harness.control.clock.now();
    tick(&mut harness.control, now);
    let report = state_of(&harness);
    assert_eq!((report.queue.len(), report.cutting.len()), (3, CUT_AT_ONCE), "one tick hands two");
    control_clips::save_manual(&mut harness.control, Some(TimeSpan::from_secs(10)), now).unwrap();
    harness.settle();
    assert_eq!(state_of(&harness).cutting.len(), 0, "the two are written");
    await_cut(&mut harness, 5);
    assert_eq!(harness.clips(ClipKind::Manual, 1).len(), 1, "the manual clip saved");
    assert_eq!(harness.auto_clips(5).len(), 5);
    harness.end();
}

#[test]
fn a_buffer_that_ends_drops_what_its_report_still_had_to_cut() {
    let _watchdog = Watchdog::new("report buffer ended", Duration::from_secs(120));
    let mut harness = harness("report-buffer-ended", settings());
    let ended = play(&mut harness, 5);
    hand_over(&mut harness, Ok(stated(5)), ended + 2);
    await_arrival(&mut harness);
    buffer_ended(&mut harness.control, 0);
    let report = state_of(&harness);
    assert!(report.queue.is_empty() && report.cutting.is_empty() && report.tally.is_none());
    wake(&mut harness);
    assert!(harness.saved().is_empty(), "nothing was handed to the disk thread");
    harness.end();
}

#[test]
fn the_hold_is_the_reports_match_length_while_its_source_runs() {
    let mut harness = harness("report-hold", settings());
    assert_eq!(hold_for(&harness.control, 0), Some(TimeSpan::from_secs(75 * 60)));
    let (owner, held) = ring_plans(&harness.control, 0);
    let settings = &harness.control.runs[0].settings;
    assert_eq!(owner.span, settings.recording.replay_buffer);
    let held = held.expect("a plan that holds a match");
    assert_eq!(held.span, TimeSpan::from_secs(75 * 60));
    assert_eq!(held.budget, settings.recording.buffer_bytes(&settings.audio, held.span));
    // The switch releases it; the run's own settings stay the user's.
    harness.control.runs[0].settings.integrations.set_report(&game(), false, true);
    assert_eq!(hold_for(&harness.control, 0), None);
    assert_eq!(ring_plans(&harness.control, 0), (owner, None));
    harness.end();
}
