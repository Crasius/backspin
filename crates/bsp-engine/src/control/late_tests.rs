//! What a game said is worth the same however late its add-on answers (module doc of `late`): the
//! same match is played twice, once with every answer at once, as a recorder has it that runs the
//! games' code itself, and once with a host that is gone for seconds in the middle of a fight, and
//! the clips are the same ones.

use std::collections::VecDeque;

use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::control::PipelineCommand;
use bsp_model::event::EventSource;
use bsp_model::game::GameId;

use super::super::detect_tests::{Harness, KILL, at, detected, markers, settings};
use super::super::push_tests::{Payload, cs2, installed};
use super::*;
use crate::holds::Hold;
use crate::test_kinds::declared;

/// A stage whose add-on host is gone from one second to another: what was asked meanwhile is
/// answered then, all at once and in its order.
struct Shaky {
    harness: Harness,
    gone: Vec<(i64, i64)>,
    waits: VecDeque<(ControlMessage, Hold)>,
}

impl Shaky {
    fn new(
        name: &str,
        game: &str,
        settings: bsp_model::settings::Settings,
        gone: &[(i64, i64)],
    ) -> Self {
        let harness = Harness::new(name, game, settings);
        Self { harness, gone: gone.to_vec(), waits: VecDeque::new() }
    }

    fn is_gone(&self, secs: i64) -> bool {
        self.gone.iter().any(|(from, to)| (*from..*to).contains(&secs))
    }

    /// The control thread's wakes up to `secs`, and the host's answers when it is back.
    fn run_to(&mut self, secs: i64) {
        while let Some((_, back)) =
            self.gone.iter().copied().find(|(from, to)| *from <= secs && *to <= secs)
        {
            self.harness.run_to(at(back));
            for (message, hold) in std::mem::take(&mut self.waits) {
                self.harness.control.arrive(ControlMessage::Late(Box::new(message), hold));
            }
            self.gone.retain(|(_, to)| *to != back);
        }
        self.harness.run_to(at(secs));
    }

    /// The game posts `payload` at `secs`.
    fn post(&mut self, Payload(game, body): Payload, secs: i64) {
        self.run_to(secs);
        let game_id = GameId::new(game);
        let hold = self.harness.control.late.holds.hold(&game_id, at(secs));
        let said = self.harness.games.pushed(game, body, at(secs));
        let message = ControlMessage::Gsi(game_id, Box::new(said), at(secs));
        if self.is_gone(secs) {
            self.waits.push_back((message, hold));
        } else {
            self.harness.control.arrive(ControlMessage::Late(Box::new(message), hold));
        }
    }

    fn command(&mut self, command: PipelineCommand, secs: i64) {
        self.run_to(secs);
        self.harness.control.arrive(ControlMessage::Command(command));
    }
}

/// What a player sees of a clip: its span, its markers, what it is filed under, its title.
fn shown(clips: &[Sidecar]) -> Vec<String> {
    let of_clip = |clip: &Sidecar| {
        let (created, title) = (clip.created, &clip.title);
        format!("{created:?} {} {:?} {:?} {title:?}", clip.duration, markers(clip), clip.facets)
    };
    clips.iter().map(of_clip).collect()
}

/// Two rounds of CS2 with a round win; the second round's first kill comes a second after the first
/// round's clip is due.
fn rounds(name: &str, gone: &[(i64, i64)]) -> Vec<String> {
    let mut stage = Shaky::new(name, "cs2", installed(&["cs2"]), gone);
    for (phase, kills, secs) in [
        ("freezetime", 0, 5),
        ("live", 0, 10),
        ("live", 1, 27),
        ("live", 2, 60),
        ("live", 3, 61),
        ("over", 3, 63),
        ("freezetime", 0, 69),
        ("live", 0, 80),
        ("live", 1, 82),
        ("live", 2, 83),
        ("over", 2, 84),
        ("freezetime", 0, 90),
    ] {
        stage.post(cs2(phase, kills), secs);
    }
    stage.run_to(150);
    let clips = stage.harness.auto_clips(2);
    assert_eq!(stage.harness.saved().len(), 2, "{name}");
    let shown = shown(&clips);
    stage.harness.end();
    shown
}

#[test]
fn a_host_that_is_gone_for_seconds_changes_no_auto_clip() {
    let prompt = rounds("late-prompt", &[]);
    let gaps: [&[(i64, i64)]; 5] = [
        // From before the game's first word: the host starts late.
        &[(1, 24)],
        // Between two kills, and back only after the round was decided.
        &[(59, 66)],
        // Over the end of one round and the start of the next.
        &[(62, 85)],
        // Again and again.
        &[(26, 30), (60, 62), (63, 70), (82, 91)],
        // A second here and there.
        &[(27, 28), (61, 62), (83, 84)],
    ];
    for (number, gone) in (0..).zip(gaps) {
        assert_eq!(rounds(&format!("late-{number}"), gone), prompt, "{gone:?}");
    }
}

/// The replay buffer decides how long a clip can wait: before it loses the clip's start the clip is
/// cut with what is known, and the end of the wait makes no second one of it.
#[test]
fn a_clip_is_cut_before_the_buffer_loses_its_start_whatever_waits() {
    let mut stage = Shaky::new("late-ring", "cs2", installed(&["cs2"]), &[(40, 300)]);
    for (phase, kills, secs) in
        [("freezetime", 0, 5), ("live", 0, 10), ("live", 1, 27), ("live", 2, 30)]
    {
        stage.post(cs2(phase, kills), secs);
    }
    stage.post(cs2("live", 2), 41);
    // The window starts at 15 s, and the buffer of 120 s less its margin holds that until 130 s.
    stage.run_to(129);
    assert!(stage.harness.saved().is_empty(), "the round may still go on");
    stage.run_to(131);
    let clips = stage.harness.auto_clips(1);
    assert_eq!(markers(&clips[0]).len(), 2);
    stage.harness.end();
}

/// A manual clip is cut at the key and gets the markers and the facets of what was said before it,
/// although the add-on answers later; a recording that is stopped keeps the last kill, and one that
/// starts meanwhile does not get what was said before it.
#[test]
fn a_manual_clip_and_a_recording_keep_what_was_said_before_the_key() {
    let play = |name: &str, gone: &[(i64, i64)]| {
        let mut stage = Shaky::new(name, "cs2", installed(&["cs2"]), gone);
        stage.post(cs2("live", 0), 10);
        stage.post(cs2("live", 1), 20);
        let save = |secs| PipelineCommand::SaveClip { length: None, at: at(secs) };
        stage.command(save(21), 21);
        stage.run_to(24);
        let clips = stage.harness.clips(ClipKind::Manual, 1);
        let shown = shown(&clips);
        assert_eq!(markers(&clips[0]).len(), 1, "{name}");

        stage.post(cs2("live", 2), 30);
        stage.command(PipelineCommand::ToggleRecording { at: at(31) }, 31);
        stage.run_to(34);
        let marked = |stage: &Shaky| {
            let recording = stage.harness.control.recording.as_ref();
            recording.map(|(_, own)| own.markers().iter().map(|event| event.time).collect())
        };
        assert_eq!(marked(&stage), Some(Vec::new()), "{name}: not the kill before its start");
        stage.post(cs2("live", 3), 40);
        let kept = stage.harness.control.recording.as_ref().unwrap().1.marks_of();
        stage.command(PipelineCommand::ToggleRecording { at: at(41) }, 41);
        stage.run_to(45);
        assert_eq!(marked(&stage), None, "{name}: it ended");
        let times: Vec<Timestamp> =
            kept.lock().unwrap().events.iter().map(|event| event.time).collect();
        assert_eq!(times, [at(40)], "{name}: the kill just before the stop");
        stage.harness.end();
        shown
    };
    let prompt = play("late-keys-prompt", &[]);
    assert_eq!(play("late-keys", &[(20, 23), (30, 33), (40, 43)]), prompt);
}

/// What a game says last counts although it is closed before the answer is there.
#[test]
fn the_last_kills_before_a_game_ends_still_make_their_clip() {
    let play = |name: &str, gone: &[(i64, i64)]| {
        let mut stage = Shaky::new(name, "cs2", installed(&["cs2"]), gone);
        stage.post(cs2("live", 0), 10);
        stage.post(cs2("live", 1), 40);
        stage.post(cs2("live", 2), 42);
        stage.run_to(43);
        let ended = WatchEvent::GameGone { game: GameId::new("cs2"), pid: 0 };
        watched(&mut stage.harness.control, ended, at(43));
        stage.run_to(46);
        assert!(stage.harness.control.runs.is_empty(), "{name}");
        let clips = stage.harness.auto_clips(1);
        let marked: Vec<_> =
            clips[0].markers.iter().map(|m| (m.kind.clone(), m.at, m.source)).collect();
        stage.harness.end();
        marked
    };
    let prompt = play("late-end-prompt", &[]);
    assert_eq!(prompt.len(), 2);
    assert_eq!(play("late-end", &[(41, 45)]), prompt);
}

/// An event of the detector waits for what its game said before it, in the order they came, and for
/// nothing of another game.
#[test]
fn an_event_of_the_detector_comes_after_what_its_game_said_before_it() {
    let mut harness = Harness::new("late-detector", "the-finals", settings());
    let game = GameId::new("the-finals");
    let kill = declared("the-finals", KILL);
    let marks = |harness: &Harness| -> Vec<EventSource> {
        let run = harness.control.holder_run();
        run.events.within(at(0), at(100)).map(|event| event.source).collect()
    };
    harness.run_to(at(20));
    let other = harness.control.late.holds.hold(&GameId::new("cs2"), at(10));
    harness.control.arrive(detected(&game, kill, 20));
    assert_eq!(marks(&harness).len(), 1, "nothing of its own waits");
    let hold = harness.control.late.holds.hold(&game, at(21));
    harness.run_to(at(22));
    harness.control.arrive(detected(&game, kill, 22));
    harness.run_to(at(23));
    assert_eq!(marks(&harness).len(), 1, "it waits");
    drop(hold);
    harness.control.arrive(detected(&game, kill, 23));
    assert_eq!(marks(&harness).len(), 1, "behind the one that waits");
    harness.run_to(at(24));
    let times: Vec<Timestamp> =
        harness.control.holder_run().events.within(at(0), at(100)).map(|own| own.time).collect();
    assert_eq!(times, [at(20), at(22), at(23)]);

    // A hold that never ends does not take the clip with it.
    let forever = harness.control.late.holds.hold(&game, at(30));
    harness.run_to(at(31));
    harness.control.arrive(detected(&game, kill, 31));
    harness.run_to(at(31) + EVENT_WAIT + TimeSpan::from_secs(1));
    assert_eq!(marks(&harness).len(), 4);
    drop((other, forever));
    harness.end();
}
