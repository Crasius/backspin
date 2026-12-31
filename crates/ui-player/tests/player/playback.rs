use bsp_decode::DecodeError;
use bsp_decode::test_support::failing;
use bsp_media::test_support::{FRAMES, TempDir, frames, write_clip, write_cut_recording};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use ui_player::{FailReason, PlayerState};

use crate::support::Rig;

/// Advances the clock frame by frame from frame `from` to frame `to` and checks that each one
/// shows, in order.
fn play_through(rig: &mut Rig, from: i64, to: i64) {
    for n in from + 1..=to {
        rig.clock.advance(frames(n) - frames(n - 1));
        rig.settle_on(usize::try_from(n).unwrap());
    }
}

#[test]
fn a_clip_opens_on_its_first_frame_with_its_shape_and_its_tracks() {
    let dir = TempDir::new("open");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    let mut rig = Rig::open(&path);
    rig.assert_shows(0);
    let player = rig.player();
    assert_eq!(player.state(), PlayerState::Ready);
    let clip = player.clip().unwrap();
    assert_eq!((clip.width, clip.height, clip.truncated), (320, 180, false));
    assert_eq!(clip.frame_rate.frame_duration(), frames(1));
    assert_eq!(player.duration(), TimeSpan::from_secs(3));
    let kinds: Vec<_> = player.tracks().iter().map(|track| track.info.kind).collect();
    assert_eq!(kinds, [AudioTrackKind::Game, AudioTrackKind::Microphone]);
    assert!(
        player
            .tracks()
            .iter()
            .all(|track| track.info.playable() && (track.volume - 1.0).abs() < f32::EPSILON)
    );
    assert_eq!(player.position(), TimeSpan::ZERO);
}

/// The clip's last group is damaged, so the picture that a seek there holds the clock for never comes.
#[test]
fn a_seek_into_a_damaged_last_group_while_playing_ends_with_the_reason() {
    let dir = TempDir::new("damaged-end");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let gpu = failing((60, FRAMES), DecodeError::Damaged);
    let mut rig = Rig::with_gpu(egui::vec2(640.0, 360.0), gpu);
    rig.player().open(&path);
    rig.settle("the first frame", |player| player.shown().is_some());
    rig.play();
    rig.player().seek(frames(75));
    rig.settle("the end of the wait", |player| !player.waits_for_picture());
    assert_eq!(rig.player().state(), PlayerState::Failed(FailReason::Damaged));
}

#[test]
fn one_second_plays_frame_by_frame_on_the_fake_clock() {
    let dir = TempDir::new("play");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.play();
    assert_eq!(rig.player().state(), PlayerState::Playing);
    play_through(&mut rig, 0, 30);
    assert_eq!(rig.player().position(), TimeSpan::from_secs(1));
    rig.assert_shows(30);
    // Every frame was uploaded once, in order.
    let uploads: Vec<usize> = rig.painted.lock().unwrap().uploads.iter().map(|u| u.0).collect();
    assert_eq!(uploads, (0..=30).collect::<Vec<_>>());
    // Paused, the clock moves on and the picture stays.
    rig.player().pause();
    rig.clock.advance(TimeSpan::from_secs(1));
    rig.harness.step();
    assert_eq!(rig.player().position(), TimeSpan::from_secs(1));
    assert_eq!(rig.player().shown().unwrap().index, 30);
}

#[test]
fn a_seek_into_the_second_gop_shows_exactly_that_frame_and_steps_go_both_ways() {
    let dir = TempDir::new("seek");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.player().seek(frames(45) + TimeSpan::from_millis(10));
    rig.settle_on(45);
    rig.assert_shows(45);
    assert_eq!(rig.player().position(), frames(45) + TimeSpan::from_millis(10));
    // Back across the ring's edge (six behind) and forward across its other edge (three ahead).
    for target in (38..45).rev() {
        rig.player().step(-1);
        rig.settle_on(target);
        rig.assert_shows(target);
        assert_eq!(rig.player().position(), frames(i64::try_from(target).unwrap()));
    }
    for target in 39..=50 {
        rig.player().step(1);
        rig.settle_on(target);
        rig.assert_shows(target);
    }
    // A seek back into the first GOP decodes from frame 0.
    rig.player().seek(frames(10));
    rig.settle_on(10);
    rig.assert_shows(10);
    // Steps stop at the clip's first frame.
    rig.player().seek(TimeSpan::ZERO);
    rig.settle_on(0);
    rig.player().step(-1);
    rig.harness.step();
    assert_eq!(rig.player().shown().unwrap().index, 0);
}

#[test]
fn scrubbing_shows_the_keyframe_at_once_and_the_exact_frame_when_the_pointer_rests() {
    let dir = TempDir::new("scrub");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.player().scrub(frames(50));
    rig.settle_on(30);
    rig.assert_shows(30);
    // The pointer moves on inside the GOP: the keyframe stays, nothing is decoded.
    rig.player().scrub(frames(55));
    for _ in 0..5 {
        rig.harness.step();
    }
    assert_eq!(rig.player().shown().unwrap().index, 30);
    // It rests: the exact frame follows.
    rig.clock.advance(ui_player::REST);
    rig.settle_on(55);
    rig.assert_shows(55);
    assert_eq!(rig.player().position(), frames(55));
}

#[test]
fn playback_reaches_the_end_and_plays_again_from_the_start() {
    let dir = TempDir::new("end");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.player().seek(frames(80));
    rig.settle_on(80);
    rig.play();
    let last = i64::try_from(FRAMES).unwrap() - 1;
    play_through(&mut rig, 80, last);
    rig.clock.advance(TimeSpan::from_secs(1));
    rig.settle("the end", |player| player.state() == PlayerState::Ended);
    assert_eq!(rig.player().position(), TimeSpan::from_secs(3));
    rig.assert_shows(FRAMES - 1);
    rig.play();
    assert_eq!(rig.player().position(), TimeSpan::ZERO);
    rig.settle_on(0);
    play_through(&mut rig, 0, 3);
    rig.assert_shows(3);
}

#[test]
fn a_seek_while_playing_jumps_and_plays_on() {
    let dir = TempDir::new("seek-playing");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.play();
    play_through(&mut rig, 0, 5);
    rig.player().seek(frames(70));
    assert_eq!(rig.player().state(), PlayerState::Playing);
    rig.settle_on(70);
    rig.assert_shows(70);
    rig.started();
    play_through(&mut rig, 70, 75);
    rig.assert_shows(75);
}

#[test]
fn a_truncated_recording_opens_and_plays_to_its_last_fragment() {
    let dir = TempDir::new("truncated");
    let path = dir.join("recording.mp4");
    write_cut_recording(&path);
    let mut rig = Rig::open(&path);
    rig.assert_shows(0);
    let clip = rig.player().clip().unwrap();
    assert!(clip.truncated);
    // Two complete fragments of a second each survive the cut (the audio may reach a packet
    // further than the video).
    let duration = rig.player().duration();
    assert!(duration >= TimeSpan::from_secs(2) && duration < frames(61), "{duration:?}");
    rig.player().seek(frames(50));
    rig.settle_on(50);
    rig.play();
    play_through(&mut rig, 50, 59);
    rig.clock.advance(TimeSpan::from_secs(1));
    rig.settle("the end", |player| player.state() == PlayerState::Ended);
    rig.assert_shows(59);
}

#[test]
fn a_missing_file_fails_with_its_reason() {
    let dir = TempDir::new("missing");
    let mut rig = Rig::new(egui::vec2(320.0, 180.0));
    rig.player().open(&dir.join("gone.mp4"));
    rig.settle("the failure", |player| matches!(player.state(), PlayerState::Failed(_)));
    let PlayerState::Failed(reason) = rig.player().state() else { unreachable!() };
    assert_eq!(reason, ui_player::FailReason::Missing);
    rig.player().close();
    assert_eq!(rig.player().state(), PlayerState::Empty);
}

/// Regression: a page that asked where the clip is waited for the thread that moves it, with every frame.
#[test]
fn a_frame_is_told_the_position_it_began_with() {
    let dir = TempDir::new("position-seen");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[], None);
    let mut rig = Rig::open(&path);
    rig.play();
    let clock = std::sync::Arc::clone(&rig.clock);
    let player = rig.player();
    clock.advance(frames(5));
    assert_eq!((player.position_seen(), player.position()), (TimeSpan::ZERO, frames(5)));
    player.update();
    assert_eq!(player.position_seen(), frames(5));
}
