use bsp_model::game::GameId;
use bsp_model::stats::RecorderState;
use bsp_model::time::{TimeSpan, Timestamp};

use super::Effect::{
    EndRecording, Retarget, StartPipeline, StartRecording, StopPipeline, StopRecording,
};
use super::*;

fn t(s: i64) -> Timestamp {
    Timestamp::from_hns(s * 10_000_000)
}

/// The recording that began at `s`: a new file of it keeps the id.
fn id(s: i64) -> RecordingId {
    RecordingId(t(s).as_hns().cast_unsigned())
}

fn seen(game: &GameId) -> Input {
    Input::GameSeen { game: game.clone(), restart: false }
}

#[test]
fn a_game_starts_buffering_with_the_setting_and_its_end_stops_everything() {
    let cs2 = GameId::new("cs2");
    let mut session = Session::default();
    assert_eq!(session.state(t(0)), RecorderState::WaitingForGame);
    assert_eq!(session.apply(seen(&cs2), true, t(0)), Ok(vec![StartPipeline]));
    assert_eq!(session.state(t(1)), RecorderState::Buffering { game: cs2.clone() });
    assert!(session.buffering() && session.pipeline_runs());
    assert_eq!(session.apply(seen(&cs2), true, t(2)), Ok(vec![]), "the same sighting again");
    assert_eq!(session.apply(Input::GameGone, true, t(3)), Ok(vec![StopPipeline]));
    assert_eq!(session.state(t(3)), RecorderState::WaitingForGame);

    assert_eq!(session.apply(seen(&cs2), false, t(4)), Ok(vec![]));
    assert_eq!(session.state(t(4)), RecorderState::Idle { game: cs2 });
    assert!(!session.pipeline_runs());
}

#[test]
fn toggles_without_a_game_fail_and_with_a_game_move_between_the_phases() {
    let game = GameId::new("the-finals");
    let mut session = Session::default();
    assert_eq!(session.apply(Input::ToggleBuffer, true, t(0)), Err(no_game()));
    assert_eq!(session.apply(Input::ToggleRecording { at: t(0) }, true, t(0)), Err(no_game()));
    assert_eq!(session.apply(Input::RecordingEnded, true, t(0)), Ok(vec![]));

    session.apply(seen(&game), false, t(0)).unwrap();
    assert_eq!(session.apply(Input::ToggleBuffer, false, t(1)), Ok(vec![StartPipeline]));
    assert_eq!(
        session.apply(Input::ToggleRecording { at: t(2) }, false, t(2)),
        Ok(vec![StartRecording])
    );
    assert_eq!(
        session.state(t(12)),
        RecorderState::Recording {
            game: game.clone(),
            id: id(2),
            buffering: true,
            elapsed: TimeSpan::from_secs(10)
        }
    );
    // The buffer off during a recording keeps the pipeline and refuses clips.
    assert_eq!(session.apply(Input::ToggleBuffer, false, t(13)), Ok(vec![]));
    assert!(!session.buffering() && session.pipeline_runs());
    // Stopping the recording now also stops the pipeline: the buffer is off.
    assert_eq!(
        session.apply(Input::ToggleRecording { at: t(14) }, false, t(14)),
        Ok(vec![EndRecording, StopPipeline])
    );
    assert_eq!(session.state(t(14)), RecorderState::Idle { game: game.clone() });
    // A recording from idle starts the pipeline first.
    assert_eq!(
        session.apply(Input::ToggleRecording { at: t(15) }, false, t(15)),
        Ok(vec![StartPipeline, StartRecording])
    );
    let since_15 = RecorderState::Recording {
        game,
        id: id(15),
        buffering: false,
        elapsed: t(16).since(t(15)),
    };
    assert_eq!(session.state(t(16)), since_15);
}

#[test]
fn a_game_gone_mid_recording_finishes_the_file_and_stops_the_pipeline() {
    let game = GameId::new("cs2");
    let mut session = Session::default();
    session.apply(seen(&game), true, t(0)).unwrap();
    session.apply(Input::ToggleRecording { at: t(1) }, true, t(1)).unwrap();
    assert_eq!(session.apply(Input::GameGone, true, t(5)), Ok(vec![EndRecording, StopPipeline]));
    assert_eq!(session.state(t(5)), RecorderState::WaitingForGame);
}

#[test]
fn a_recording_that_ends_on_its_own_returns_to_the_buffer_phase() {
    let game = GameId::new("cs2");
    let mut session = Session::default();
    session.apply(seen(&game), true, t(0)).unwrap();
    session.apply(Input::ToggleRecording { at: t(1) }, true, t(1)).unwrap();
    assert_eq!(session.apply(Input::RecordingEnded, true, t(2)), Ok(vec![]));
    assert_eq!(session.state(t(2)), RecorderState::Buffering { game: game.clone() });
    session.apply(Input::ToggleRecording { at: t(2) }, true, t(2)).unwrap();
    let stop = Input::ToggleRecording { at: t(3) };
    assert_eq!(session.apply(stop, true, t(3)), Ok(vec![StopRecording]), "the stages go on");
    session.apply(Input::ToggleBuffer, true, t(3)).unwrap();
    session.apply(Input::ToggleRecording { at: t(4) }, true, t(4)).unwrap();
    assert_eq!(session.apply(Input::RecordingEnded, true, t(5)), Ok(vec![StopPipeline]));
    assert_eq!(session.state(t(5)), RecorderState::Idle { game });
}

#[test]
fn a_restart_starts_the_pipeline_anew_and_continues_a_recording_in_a_new_file() {
    let game = GameId::new("cs2");
    let mut session = Session::default();
    session.apply(seen(&game), true, t(0)).unwrap();
    let restart = Input::GameSeen { game: game.clone(), restart: true };
    assert_eq!(session.apply(restart.clone(), true, t(1)), Ok(vec![StopPipeline, StartPipeline]));
    session.apply(Input::ToggleRecording { at: t(2) }, true, t(2)).unwrap();
    assert_eq!(
        session.apply(restart, true, t(9)),
        Ok(vec![EndRecording, StopPipeline, StartPipeline, StartRecording])
    );
    let new_file = RecorderState::Recording {
        game,
        id: id(2),
        buffering: true,
        elapsed: TimeSpan::from_secs(1),
    };
    assert_eq!(session.state(t(10)), new_file, "the recording restarted at the restart");
}

/// Module doc, New target: the buffer keeps its ring, a recording continues in a new file, an
/// idle game asks for nothing.
#[test]
fn a_new_target_moves_the_stages_and_continues_a_recording_in_a_new_file() {
    let game = GameId::new("cs2");
    let mut session = Session::default();
    session.apply(seen(&game), false, t(0)).unwrap();
    assert_eq!(session.apply(Input::NewTarget, true, t(1)), Ok(vec![]), "idle");
    session.apply(Input::ToggleBuffer, true, t(1)).unwrap();
    assert_eq!(session.apply(Input::NewTarget, true, t(2)), Ok(vec![Retarget]));
    session.apply(Input::ToggleRecording { at: t(3) }, true, t(3)).unwrap();
    assert_eq!(
        session.apply(Input::NewTarget, true, t(9)),
        Ok(vec![EndRecording, Retarget, StartRecording])
    );
    let new_file = RecorderState::Recording {
        game,
        id: id(3),
        buffering: true,
        elapsed: TimeSpan::from_secs(1),
    };
    assert_eq!(session.state(t(10)), new_file, "the recording restarted at the new target");
}

/// Module doc, Pending auto clips: the steps that end the ring, the buffer or the game, and the
/// steps that keep all three.
#[test]
fn only_a_step_that_ends_the_ring_the_buffer_or_the_game_ends_the_pending_auto_clips() {
    let cs2 = GameId::new("cs2");
    let record = |s| Input::ToggleRecording { at: t(s) };
    let restart = Input::GameSeen { game: cs2.clone(), restart: true };
    let (buffer, gone) = (Input::ToggleBuffer, Input::GameGone);
    let buffering = vec![seen(&cs2)];
    let recording = vec![seen(&cs2), record(1)];
    let recording_buffer_off = vec![seen(&cs2), record(1), buffer.clone()];
    let idle = vec![seen(&cs2), buffer.clone()];
    let waiting = Vec::new();
    let cases = [
        ("game gone while buffering", &buffering, gone.clone(), true),
        ("game gone while recording", &recording, gone.clone(), true),
        ("game gone while idle", &idle, gone, true),
        ("buffer off", &buffering, buffer.clone(), true),
        ("buffer off during a recording", &recording, buffer.clone(), true),
        ("restart", &buffering, restart.clone(), true),
        ("restart during a recording", &recording, restart, true),
        ("new target", &buffering, Input::NewTarget, false),
        ("new target during a recording", &recording, Input::NewTarget, false),
        ("a recording without the buffer stops", &recording_buffer_off, record(2), true),
        ("the same sighting", &buffering, seen(&cs2), false),
        ("a recording starts", &buffering, record(2), false),
        ("a recording stops into buffering", &recording, record(2), false),
        ("buffer on", &idle, buffer.clone(), false),
        ("buffer on during a recording", &recording_buffer_off, buffer, false),
        ("the first game", &waiting, seen(&cs2), false),
    ];
    for (name, before, step, expected) in cases {
        let mut session = Session::default();
        for input in before.iter().cloned() {
            session.apply(input, true, t(0)).unwrap();
        }
        let mut next = session.clone();
        let effects = next.apply(step, true, t(3)).unwrap();
        assert_eq!(session.ends_pending_clips(&next, &effects), expected, "{name}");
    }
}

#[test]
fn a_pipeline_that_fails_to_start_leaves_the_game_idle() {
    let game = GameId::new("cs2");
    let mut session = Session::default();
    session.apply(seen(&game), true, t(0)).unwrap();
    assert_eq!(session.apply(Input::PipelineFailed, true, t(0)), Ok(vec![]));
    assert_eq!(session.state(t(0)), RecorderState::Idle { game });
}
