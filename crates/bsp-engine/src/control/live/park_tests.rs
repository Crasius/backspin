//! Park and resume on the control thread (module doc, Park, Resume, A failed resume): two runs made
//! by the watcher's sightings, the capture handed between them by a scripted focus, each buffer a
//! test stage on a ring the clock fills while its stages run and leaves alone while they are parked
//! (`Scope::with_test_stages`), through the real control and disk paths of the detector tests'
//! harness (`control::detect_tests`). No test reads the foreground, opens a device or reads a stats
//! folder of the user's.
//!
//! The harness's video has a keyframe every whole second, so a buffer that resumes at a
//! decision at `x.75` s begins its new stretch at the next whole second.

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_events::stats_files::{Highscore, StatsUpdate};
use bsp_gpu::AdapterInfo;
use bsp_model::clip::VideoCodec::{Av1, Hevc};
use bsp_model::clip::{ClipKind, Facet, FacetKind, Sidecar};
use bsp_model::control::{CodecSupport, EncodeSupport, EncoderBackend};
use bsp_model::event::{Confidence, Event, EventSource};
use bsp_model::game::GameId;
use bsp_model::settings::{GameField, RateControl, Settings};
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::Bitrate;
use bsp_ring::{FrameKind, PacketKind};

use super::*;
use crate::control::detect_tests::{Harness, KILL, at, detected, edit_rules, near, settings};
use crate::control::session::Input;
use crate::control::settings::take_sent;
use crate::control::sources::stats_tests::{post as post_stats, watch};
use crate::control::{ControlMessage, Scope, clips, effects};
use crate::test_kinds::declared;

fn finals() -> GameId {
    GameId::new("the-finals")
}

fn kovaaks() -> GameId {
    GameId::new("kovaaks")
}

fn battlefield() -> GameId {
    GameId::new("battlefield-6")
}

fn secs(secs: i64) -> TimeSpan {
    TimeSpan::from_secs(secs)
}

fn millis(millis: i64) -> TimeSpan {
    TimeSpan::from_millis(millis)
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

/// Puts `game` in front at `secs` and runs the control thread until its run holds the capture;
/// the time of the decision.
fn hand_to(harness: &mut Harness, game: &GameId, secs: i64) -> Timestamp {
    harness.run_to(at(secs));
    harness.focus(Some(game));
    for _wake in 0..8 {
        let next = harness.control.clock.now() + millis(250);
        harness.run_to(next);
        if harness.holder() == Some(game) {
            return next;
        }
    }
    panic!("the capture did not follow the focus to {}", game.as_str());
}

/// The buffer of the run of `game`.
fn live<'a>(harness: &'a Harness, game: &GameId) -> &'a Live {
    harness.run(game).live.as_ref().expect("the run holds a buffer")
}

/// What the ring of `game`'s buffer holds: its video packets pushed, its span and its bytes.
fn held(harness: &Harness, game: &GameId) -> (u64, TimeSpan, ByteSize) {
    let outer = live(harness, game).ring().outer();
    (outer.ring.video_packets, outer.buffer_span, outer.buffer_bytes)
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
        kill.pre_roll = secs(before);
        kill.post_roll = secs(after);
    });
}

/// A kill of `game`'s detector at `time`, as the video thread sends it.
fn kill_at(game: &GameId, time: Timestamp) -> ControlMessage {
    let kind = declared(game.as_str(), KILL);
    let event = Event::new(kind, time, EventSource::Detector);
    ControlMessage::Detected(
        game.clone(),
        Event { confidence: Confidence::from_percent(90), ..event },
    )
}

/// A KovaaK's run of `run` seconds that ended at `ended` seconds, its file read at `read`.
fn kovaaks_run(harness: &mut Harness, run: i64, ended: i64, read: i64) {
    let wall = |secs: i64| WallTime::from_unix_millis(1_762_500_000_000 + secs * 1000);
    let highscore = Highscore {
        run: secs(run),
        title: "VT FlyTS Advanced S5 - 541".to_owned(),
        ended: wall(ended),
        facets: vec![Facet { kind: FacetKind::Scenario, value: "VT FlyTS Advanced S5".to_owned() }],
    };
    post_stats(harness, StatsUpdate::Highscore(kovaaks(), highscore), read);
}

/// The clips of `game` among `clips`, oldest first.
fn of<'a>(clips: &'a [Sidecar], game: &GameId) -> Vec<&'a Sidecar> {
    clips.iter().filter(|clip| clip.game == *game).collect()
}

fn durations(clips: &[&Sidecar]) -> Vec<TimeSpan> {
    clips.iter().map(|clip| clip.duration).collect()
}

/// The two-game scenario at the control level: THE
/// FINALS buffers 30 s, KovaaK's takes the capture, THE FINALS takes it back.
///
/// - The switch parks THE FINALS' buffer: its ring holds the same packets afterwards (never
///   emptied, never written).
/// - KovaaK's highscore 10 s later makes KovaaK's clip from its own ring, from the run's start.
/// - A manual clip anchored before the switch still returns THE FINALS' first 30 s; one 3 s
///   after the switch saves KovaaK's part and THE FINALS' part.
/// - A detector event of THE FINALS handled after the switch is cut from its parked ring.
/// - KovaaK's highscore whose update arrives after the switch back is saved from KovaaK's parked
///   ring and ends at the park.
/// - THE FINALS' kill 5 s after the switch back makes a clip from its resume keyframe; a kill
///   0.5 s before that keyframe still gets its clip from that keyframe.
/// - KovaaK's run that ends in its hole, with no later stretch, makes no clip and one info line,
///   no `CommandFailed`.
#[test]
fn the_two_game_scenario_keeps_each_buffer_across_the_switches() {
    let folder = std::env::temp_dir().join(format!("bsp-engine-park-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut sent = settings();
    only_kill(&mut sent, "the-finals", 15, 1);
    edit_rules(&mut sent, "kovaaks", |rules| {
        rules.cooldown = TimeSpan::ZERO;
        let highscore = rules.target_mut("highscore").expect("KovaaK's declares highscores");
        (highscore.enabled, highscore.pre_roll, highscore.post_roll) = (true, secs(0), secs(3));
    });
    let mut harness = Harness::with_runs("park-scenario", Scope::default(), sent);
    harness.see(&finals(), 1);
    // The watch of a folder of the test's own, before KovaaK's run follows it.
    watch(&mut harness, "kovaaks", &folder);
    harness.see(&kovaaks(), 2);
    post_stats(&mut harness, StatsUpdate::Watching(kovaaks()), 1);

    let switch = hand_to(&mut harness, &kovaaks(), 30);
    assert_eq!(switch, at(30) + millis(750), "polled, then held for half a second");
    assert!(live(&harness, &finals()).parked_since().is_some(), "THE FINALS' buffer is parked");
    let parked = held(&harness, &finals());
    assert!(parked.1 >= secs(30), "it buffered 30 s: {:?}", parked.1);

    // At 33 s THE FINALS' kill at 29 s comes in late; at 33.75 s two manual clips.
    harness.run_to(at(33));
    harness.control.handle(detected(&finals(), declared("the-finals", KILL), 29));
    harness.run_to(switch + secs(3));
    clips::save_manual(&mut harness.control, Some(secs(30)), at(30)).unwrap();
    clips::save_manual(&mut harness.control, Some(secs(30)), switch + secs(3)).unwrap();
    // KovaaK's run of 6 s ended at 40 s; its file is read at 41 s.
    kovaaks_run(&mut harness, 6, 40, 41);
    harness.run_to(at(44));
    assert_eq!(held(&harness, &finals()), parked, "the parked ring holds what it held");

    // KovaaK's run of 4 s ended at 45 s; its file is read at 47 s, after the switch back.
    let back = hand_to(&mut harness, &finals(), 45);
    assert_eq!(back, at(45) + millis(750));
    harness.control.handle(kill_at(&finals(), back - millis(250)));
    kovaaks_run(&mut harness, 4, 45, 47);
    // No wait for the disk thread: its queue holds every clip so far (`clips::disk`, The queue).
    harness.run_to(at(51));
    harness.control.handle(detected(&finals(), declared("the-finals", KILL), 51));
    // KovaaK's ring serves its first run from its first keyframe at 31 s, after the switch to it
    // at 30.75 s: no packet before its stretch.
    let theirs = live(&harness, &kovaaks());
    let (_, snapshot) = theirs.ring().clip(theirs.specs(), at(20), at(43), at(34)).unwrap();
    let first = snapshot.iter().find(|p| matches!(p.kind, PacketKind::Video(_))).unwrap();
    assert_eq!(first.kind, PacketKind::Video(FrameKind::Key), "it starts at a keyframe");
    assert!(first.pts >= switch && first.pts == at(31), "at its stretch's start: {:?}", first.pts);
    drop(snapshot);
    let lines = Lines::default();
    lines.capture(|| {
        // A run of 2 s that ended at 50 s, in KovaaK's hole: nothing of it is on screen.
        kovaaks_run(&mut harness, 2, 50, 52);
        harness.run_to(at(56));
    });
    assert_eq!(lines.count(&["auto clip was skipped", "KovaaK", "not on screen"]), 1);

    let auto = harness.auto_clips(5);
    let manual = harness.clips(ClipKind::Manual, 3);
    assert_eq!(harness.failures(), [], "no CommandFailed");
    // THE FINALS: the late kill from the parked ring (14 to 30 s); the kill 0.5 s before the
    // resume keyframe at 46 s from that keyframe to its end at 46.5 s; the kill at 51 s from
    // that keyframe (its window began at 36 s) to 52 s.
    let expected = [secs(16), millis(500), secs(6)];
    let theirs = durations(&of(&auto, &finals()));
    assert_eq!(theirs.len(), 3, "{theirs:?}");
    for (made, expected) in theirs.iter().zip(expected) {
        assert!(near(*made, expected), "THE FINALS: {theirs:?}");
    }
    // KovaaK's: the run from 34 s to 43 s; the run from 41 s, cut at the park at 45.75 s.
    let theirs = durations(&of(&auto, &kovaaks()));
    assert_eq!(theirs.len(), 2, "{theirs:?}");
    assert!(near(theirs[0], secs(9)) && near(theirs[1], millis(4_750)), "KovaaK's: {theirs:?}");
    // Manual, all at 33.75 s: THE FINALS' first 30 s; then KovaaK's 2.75 s from its first
    // keyframe at 31 s and THE FINALS' part from 3 s to its park at 30.75 s.
    let mut finals_parts = durations(&of(&manual, &finals()));
    finals_parts.sort();
    let kovaaks_parts = durations(&of(&manual, &kovaaks()));
    assert_eq!((finals_parts.len(), kovaaks_parts.len()), (2, 1), "{manual:?}");
    assert!(near(finals_parts[0], millis(27_750)), "THE FINALS' part: {finals_parts:?}");
    assert!(near(finals_parts[1], secs(30)), "THE FINALS' first 30 s: {finals_parts:?}");
    assert!(near(kovaaks_parts[0], millis(2_750)), "KovaaK's part: {kovaaks_parts:?}");
    assert_eq!(harness.stages().starts(&finals()), 1, "one buffer, parked and resumed");
    harness.control.stats.stop();
    harness.end();
    std::fs::remove_dir_all(folder).unwrap();
}

/// A recording pins the capture: while THE FINALS records, the
/// focus on Battlefield 6 keeps THE FINALS' stages running, so its file has no hole.
/// Battlefield 6's kill makes a clip only when its parked ring serves it: one inside its earlier
/// stretch does, one in its hole makes one info line.
#[test]
fn a_recording_keeps_the_capture_and_the_game_behind_clips_only_what_its_ring_serves() {
    let mut sent = settings();
    only_kill(&mut sent, "battlefield-6", 3, 1);
    let mut harness = Harness::with_runs("park-pin", Scope::default(), sent);
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &battlefield(), 5);
    hand_to(&mut harness, &finals(), 12);
    // The recording as the session's phase: its writer would start a thread.
    let at_record = harness.control.clock.now();
    let record = Input::ToggleRecording { at: at_record };
    let finals_run = harness.control.run_of(&finals()).unwrap();
    harness.control.runs[finals_run].session.apply(record, true, at_record).unwrap();
    let before = held(&harness, &finals());

    harness.focus(Some(&battlefield()));
    let lines = Lines::default();
    lines.capture(|| {
        harness.run_to(at(15));
        // Battlefield 6's kill at 10 s, inside its stretch from 6 s to its park at 12.75 s, and
        // one at 15 s, in its hole.
        harness.control.handle(detected(&battlefield(), declared("battlefield-6", KILL), 10));
        harness.control.handle(detected(&battlefield(), declared("battlefield-6", KILL), 15));
        harness.run_to(at(20));
    });
    assert_eq!(harness.holder(), Some(&finals()), "the recording pins the capture");
    let recording = live(&harness, &finals());
    assert_eq!(recording.parked_since(), None, "its stages never parked");
    let after = held(&harness, &finals());
    // Every frame from its resume keyframe at 13 s to 20 s: no hole.
    assert_eq!(after.0 - before.0, 20 * 60 - 13 * 60 + 1, "every frame while it records");
    assert_eq!(lines.count(&["auto clip was skipped", "Battlefield 6", "not on screen"]), 1);
    let clips = harness.auto_clips(1);
    assert_eq!(clips.len(), 1);
    assert_eq!(clips[0].game, battlefield());
    assert!(near(clips[0].duration, secs(4)), "from its parked ring: {}", clips[0].duration);
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A resume NVENC or the device refused (module doc, A failed resume) keeps the buffer parked
/// with its packets, raises the encoder issue and resumes on the next try of the rebuild's
/// schedule; the packets from before the park still clip.
#[test]
fn a_refused_resume_keeps_the_ring_and_resumes_on_a_later_try() {
    let mut harness = Harness::with_runs("park-refused", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &battlefield(), 10);
    let finals_run = harness.control.run_of(&finals()).unwrap();
    harness.control.runs[finals_run].live.as_mut().unwrap().refuse_resumes(1);
    let parked = held(&harness, &finals());

    let back = hand_to(&mut harness, &finals(), 15);
    let refused = live(&harness, &finals());
    assert!(refused.parked_since().is_some(), "still parked");
    let issue = refused.encoder_health().failure().expect("the encoder issue");
    assert!(issue.contains("did not resume") && issue.contains("try 1 of 10"), "{issue}");
    assert_eq!(held(&harness, &finals()), parked, "the ring keeps its packets");

    // The next try is due half a second after the hold began; the control thread follows the
    // holder's device after each tick (`Control::run`), the harness only ticks.
    harness.run_to(back + millis(250));
    effects::follow_device(&mut harness.control);
    assert!(live(&harness, &finals()).parked_since().is_some(), "not before its time");
    harness.run_to(back + millis(500));
    effects::follow_device(&mut harness.control);
    let resumed = live(&harness, &finals());
    assert_eq!(resumed.parked_since(), None, "resumed on the later try");
    assert_eq!(resumed.encoder_health().failure(), None, "the issue cleared");
    harness.run_to(at(20));
    assert!(held(&harness, &finals()).0 > parked.0, "the ring fills again");
    assert_eq!(harness.stages().starts(&finals()), 1, "the same buffer");
    clips::save_manual(&mut harness.control, Some(secs(5)), at(8)).unwrap();
    let clip = harness.clips(ClipKind::Manual, 1).remove(0);
    assert!(near(clip.duration, secs(5)), "the packets from before the park: {}", clip.duration);
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// Regression: the run's card was gone at a resume and another one served it. The run kept the
/// first card's codec, which the second one may not have, and its answers under the second one's
/// name.
#[test]
fn a_resume_on_another_card_asks_that_card_before_the_video_starts() {
    let mut harness = Harness::with_runs("park-card", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    let card = |luid, name: &str, backend, av1| resume::Card {
        adapter: AdapterInfo {
            name: name.to_owned(),
            luid,
            vendor: 0,
            device: 0,
            dedicated_memory: ByteSize::from_gib(8),
            driver: luid,
        },
        encode: EncodeSupport { backend, av1, hevc: CodecSupport::TenBit, ..Default::default() },
        converts: false,
    };
    let nvidia = card(1, "A", EncoderBackend::Nvenc, CodecSupport::TenBit);
    let amd = card(2, "B", EncoderBackend::Amf, CodecSupport::No);
    let never = |_| unreachable!("the session asked this card");
    // On A, on A again, on B when A is gone, and on A when it is back.
    let turns = [(&nvidia, Av1), (&nvidia, Av1), (&amd, Hevc), (&nvidia, Av1)];
    for ((card, codec), secs) in turns.into_iter().zip([10, 20, 30, 40]) {
        hand_to(&mut harness, &battlefield(), secs);
        let run = harness.control.run_of(&finals()).unwrap();
        harness.control.runs[run].live.as_mut().unwrap().on_card(card.clone());
        hand_to(&mut harness, &finals(), secs + 5);
        let live = live(&harness, &finals());
        assert_eq!(live.parked_since(), None);
        assert_eq!(live.chosen.map(resume::Chosen::codec), Some(codec), "{card:?}");
        assert_eq!(live.encoder_health().backend(), card.encode.backend);
        let offered = harness.control.shared.devices.offered(&card.adapter, never);
        assert_eq!(offered, card.encode, "the settings show it under its own name");
    }
    harness.end();
}

/// A device loss reported on a parked buffer (a stage saw it while it stopped) starts no stage:
/// the parked run waits, and its resume starts on a fresh loss, so no rebuild follows.
#[test]
fn a_loss_reported_on_a_parked_buffer_starts_no_stage() {
    let mut harness = Harness::with_runs("park-loss", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &battlefield(), 5);
    let finals_run = harness.control.run_of(&finals()).unwrap();
    let parked = harness.control.runs[finals_run].live.as_mut().unwrap();
    parked.loss.report(bsp_gpu::DeviceRemoval::Reset);
    let before = held(&harness, &finals());
    harness.run_to(at(10));
    effects::follow_device(&mut harness.control);
    let parked = live(&harness, &finals());
    assert!(parked.parked_since().is_some() && parked.rebuild.is_none(), "nothing started");
    assert_eq!(parked.encoder_health().failure(), None, "no issue");
    assert_eq!(held(&harness, &finals()), before);

    hand_to(&mut harness, &finals(), 10);
    harness.run_to(at(15));
    effects::follow_device(&mut harness.control);
    let resumed = live(&harness, &finals());
    assert!(resumed.parked_since().is_none() && resumed.rebuild.is_none(), "no rebuild");
    assert_eq!(resumed.encoder_health().failure(), None);
    assert_eq!(harness.stages().starts(&finals()), 1);
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A retarget (module doc of `effects`, Retarget): of a parked run it only takes the new
/// sighting, keeps its ring and starts nothing; of the holder its stages park and resume on the
/// new target with the same ring.
#[test]
fn a_retarget_keeps_the_ring_parked_or_running() {
    let mut harness = Harness::with_runs("park-retarget", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &battlefield(), 5);
    let finals_ring = Arc::clone(live(&harness, &finals()).ring());
    let before = held(&harness, &finals());
    harness.see(&finals(), 7);
    assert_eq!(harness.run(&finals()).sighting.pid, 7, "the new sighting");
    let parked = live(&harness, &finals());
    assert!(Arc::ptr_eq(parked.ring(), &finals_ring) && parked.parked_since().is_some());
    harness.run_to(at(8));
    assert_eq!(held(&harness, &finals()), before, "nothing started");
    assert_eq!(harness.holder(), Some(&battlefield()));

    let holder_ring = Arc::clone(live(&harness, &battlefield()).ring());
    let packets = held(&harness, &battlefield()).0;
    harness.see(&battlefield(), 8);
    let moved = live(&harness, &battlefield());
    assert!(Arc::ptr_eq(moved.ring(), &holder_ring), "the holder keeps its ring");
    assert_eq!(moved.parked_since(), None, "and runs on the new target");
    harness.run_to(at(12));
    assert!(held(&harness, &battlefield()).0 > packets, "its ring fills on");
    assert_eq!(harness.stages().starts(&battlefield()), 1);
    assert_eq!(harness.stages().starts(&finals()), 1);
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A restart-class settings change of a parked run's game (its own frame rate) ends its buffer,
/// its pending auto clip cut first from the parked ring; the holder's buffer runs on. The game's
/// next hold of the capture starts a buffer anew.
#[test]
fn a_restart_class_change_on_a_parked_run_ends_its_buffer_after_its_pending_clips() {
    let mut sent = settings();
    only_kill(&mut sent, "the-finals", 3, 10);
    let mut harness = Harness::with_runs("park-restart", Scope::default(), sent.clone());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    harness.run_to(at(9));
    harness.control.handle(detected(&finals(), declared("the-finals", KILL), 9));
    let switch = hand_to(&mut harness, &battlefield(), 10);
    let mut own = sent.clone();
    own.recording.frame_rate = 30;
    sent.per_game.set(&finals(), GameField::FrameRate, &own);
    take_sent(&mut harness.control, &sent);
    assert!(harness.run(&finals()).live.is_none(), "THE FINALS' buffer ended");
    assert_eq!(live(&harness, &battlefield()).parked_since(), None, "the holder runs on");
    assert_eq!(harness.stages().starts(&battlefield()), 1, "untouched");
    // The kill's clip, 6 s to its park at 10.75 s, though its post-roll ran to 19 s.
    let clip = harness.auto_clips(1).remove(0);
    assert_eq!(clip.game, finals());
    assert!(near(clip.duration, switch.since(at(6))), "cut first: {}", clip.duration);

    hand_to(&mut harness, &finals(), 15);
    assert_eq!(harness.stages().starts(&finals()), 2, "a buffer anew");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A buffer parked for its buffer length is released, its blocks freed; the game's next
/// hold of the capture fills a new ring.
#[test]
fn a_buffer_parked_past_its_length_is_released_and_starts_anew() {
    let mut sent = settings();
    sent.recording.replay_buffer = secs(20);
    let mut harness = Harness::with_runs("park-release", Scope::default(), sent);
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    let switch = hand_to(&mut harness, &battlefield(), 10);
    let ring = Arc::downgrade(live(&harness, &finals()).ring());
    harness.run_to(switch + secs(20) - millis(250));
    assert!(harness.run(&finals()).live.is_some(), "kept within its length");
    harness.run_to(switch + secs(20));
    assert!(harness.run(&finals()).live.is_none(), "released after its length");
    assert!(ring.upgrade().is_none(), "its ring and blocks are gone");

    hand_to(&mut harness, &finals(), 35);
    assert_eq!(harness.stages().starts(&finals()), 2, "a buffer anew");
    harness.run_to(at(40));
    assert!(held(&harness, &finals()).0 > 0, "its ring fills again");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A retarget of the recording holder whose first resume try fails (WGC refused a window that is
/// still changing): the recording splits as before, the new file's feeds wait for the resume,
/// and the later try hands them to the stages that run again (module doc, A recording waits).
#[test]
fn a_retarget_during_a_recording_keeps_the_new_file_waiting_for_a_refused_resume() {
    let mut harness = Harness::with_runs("park-retarget-rec", Scope::default(), settings());
    harness.see(&finals(), 1);
    hand_to(&mut harness, &finals(), 5);
    let run = harness.control.run_of(&finals()).unwrap();
    // The recording as the session's phase: its first file's writer would start a thread.
    let now = harness.control.clock.now();
    harness.control.runs[run].session.apply(Input::ToggleRecording { at: now }, true, now).unwrap();
    harness.control.runs[run].live.as_mut().unwrap().refuse_resumes(1);
    let recordings = harness.control.writes.recordings();

    harness.see(&finals(), 7);
    let waiting = live(&harness, &finals());
    assert!(waiting.parked_since().is_some(), "the first resume try failed");
    assert!(waiting.feed.is_some() && !waiting.audio_feeds.is_empty(), "the new file's feeds wait");
    assert_eq!(harness.control.writes.recordings(), recordings + 1, "a new file");
    assert!(harness.control.recording.is_some(), "it runs");
    assert!(harness.run(&finals()).session.recording(), "the session records on");
    assert_eq!(harness.failures(), [], "no CommandFailed");

    let retarget = harness.control.clock.now();
    harness.run_to(retarget + millis(500));
    effects::follow_device(&mut harness.control);
    let resumed = live(&harness, &finals());
    assert_eq!(resumed.parked_since(), None, "resumed on the later try");
    assert!(resumed.feed.is_none() && resumed.audio_feeds.is_empty(), "the feeds went on");
    assert!(harness.run(&finals()).session.recording(), "still recording");
    harness.end();
}

/// A run whose stages parked before their first keyframe has no video spec yet: its auto clip is
/// one info line, no `CommandFailed` (module doc of `clips`, Clips).
#[test]
fn an_auto_clip_of_a_buffer_parked_before_its_first_keyframe_is_one_info_line() {
    let mut sent = settings();
    only_kill(&mut sent, "battlefield-6", 3, 1);
    let mut harness = Harness::with_runs("park-no-video", Scope::default(), sent);
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &finals(), 5);
    let empty = Arc::new(SharedRing::new(ByteSize::from_mib(64), secs(120)));
    let mut parked = Live::without_threads(empty, Arc::new(SessionSpecs::default()));
    parked.park(&harness.control.counters, harness.control.clock.now());
    let run = harness.control.run_of(&battlefield()).unwrap();
    harness.control.runs[run].live = Some(parked);
    let lines = Lines::default();
    lines.capture(|| {
        harness.control.handle(detected(&battlefield(), declared("battlefield-6", KILL), 6));
        harness.run_to(at(10));
    });
    assert_eq!(lines.count(&["auto clip was skipped", "Battlefield 6", "not on screen"]), 1);
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A retarget of the holder moves its newest stretch, but no other game left the capture inside
/// the window: a manual clip saves the holder's part alone, never a part of a game parked before
/// the window (module doc of `clips`, A manual clip after a switch).
#[test]
fn a_manual_clip_after_a_retarget_saves_no_part_of_a_game_parked_before_its_window() {
    let mut harness = Harness::with_runs("park-retarget-manual", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &battlefield(), 5);
    hand_to(&mut harness, &finals(), 10);
    harness.run_to(at(50));
    harness.see(&finals(), 7);
    harness.run_to(at(53));
    let lines = Lines::default();
    lines.capture(|| clips::save_manual(&mut harness.control, Some(secs(30)), at(53)).unwrap());
    assert_eq!(lines.count(&["previous game's part"]), 0, "no part of Battlefield 6 tried");
    let manual = harness.clips(ClipKind::Manual, 1);
    assert_eq!(manual[0].game, finals());
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A rate control the encoder refused in its last wake before the park is spent with it: the
/// resume opens a new encoder, and no restart empties the resumed ring (module doc, Park).
#[test]
fn a_rate_refusal_just_before_a_park_restarts_nothing_after_the_resume() {
    let mut harness = Harness::with_runs("park-rate-refused", Scope::default(), settings());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &finals(), 5);
    harness.run_to(at(8));
    harness.focus(Some(&battlefield()));
    harness.run_to(at(8) + millis(500));
    assert_eq!(harness.holder(), Some(&finals()), "the focus is not held long enough yet");
    live(&harness, &finals()).encoder_health().refuse_rate();
    hand_to(&mut harness, &battlefield(), 8);
    hand_to(&mut harness, &finals(), 12);
    harness.run_to(at(15));
    assert_eq!(harness.stages().starts(&finals()), 1, "no restart emptied its ring");
    assert_eq!(harness.failures(), []);
    harness.end();
}

/// A smaller byte budget that waits for the higher bitrate's packets falls due while its buffer
/// is parked: the parked ring takes it then, not at its resume (`live::changes`, Ring).
#[test]
fn a_parked_buffer_takes_its_smaller_budget_when_it_falls_due() {
    let mut sent = settings();
    let mut harness = Harness::with_runs("park-budget", Scope::default(), sent.clone());
    harness.see(&finals(), 1);
    harness.see(&battlefield(), 2);
    hand_to(&mut harness, &finals(), 5);
    // A higher bitrate's larger budget is taken at once; the lower one's waits for its packets.
    let mut own = sent.clone();
    for mbps in [80, 1] {
        own.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(mbps));
        sent.per_game.set(&finals(), GameField::RateControl, &own);
        take_sent(&mut harness.control, &sent);
    }
    let held = live(&harness, &finals()).ring().budget();
    let changed = harness.control.clock.now();
    hand_to(&mut harness, &battlefield(), 6);
    harness.run_to(changed + secs(120) - millis(250));
    assert_eq!(live(&harness, &finals()).ring().budget(), held, "kept for the packets before");
    harness.run_to(changed + secs(120));
    let parked = live(&harness, &finals());
    assert!(parked.parked_since().is_some(), "still parked");
    assert!(parked.ring().budget() < held, "the smaller budget: {}", parked.ring().budget());
    assert_eq!(harness.failures(), []);
    harness.end();
}
