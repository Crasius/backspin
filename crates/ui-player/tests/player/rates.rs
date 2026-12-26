use bsp_media::test_support::{FRAMES, TempDir, frames, write_clip};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use ui_player::{PlayerState, Rate};

use crate::support::{Rig, due_at};

/// Moves the clock on by `span` and checks that exactly the frame due at the new position shows.
fn tick(rig: &mut Rig, span: TimeSpan) {
    rig.clock.advance(span);
    let due = due_at(rig.player().position());
    rig.settle_on(due);
    rig.assert_shows(due);
}

#[test]
fn two_times_forward_reaches_the_end_in_half_the_time() {
    let dir = TempDir::new("two-times");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.player().set_rate(Rate::Forward2);
    assert_eq!((rig.player().state(), rig.player().rate()), (PlayerState::Playing, Rate::Forward2));
    rig.started();
    // A frame of the clock at a time: the clip moves on two frames, the one due shows.
    for n in 1..=44 {
        tick(&mut rig, frames(n) - frames(n - 1));
    }
    // Just short of 1.5 s the clip still plays; at 1.5 s it has ended, on its last frame.
    rig.clock.advance(TimeSpan::from_millis(1_500) - frames(44) - TimeSpan::from_hns(1));
    rig.harness.step();
    assert_eq!(rig.player().state(), PlayerState::Playing);
    rig.clock.advance(TimeSpan::from_hns(1));
    rig.settle("the end", |player| player.state() == PlayerState::Ended);
    assert_eq!(
        (rig.player().position(), rig.player().rate()),
        (TimeSpan::from_secs(3), Rate::Paused)
    );
}

#[test]
fn one_time_backward_from_the_end_shows_every_frame_and_stops_on_the_first() {
    let dir = TempDir::new("backward");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    let end = rig.player().duration();
    rig.player().seek(end);
    rig.settle_on(FRAMES - 1);
    rig.player().set_rate(Rate::Back1);
    assert_eq!(rig.player().rate(), Rate::Back1);
    // Frame by frame back across two GOP boundaries: each one exactly, from the step ring or the
    // decoder.
    let mut at = end;
    for n in (1..FRAMES).rev() {
        let target = frames(i64::try_from(n).unwrap());
        tick(&mut rig, at - target);
        at = target;
    }
    // The start: paused on the first frame, and it stays there.
    rig.clock.advance(at);
    rig.settle("the start", |player| player.state() == PlayerState::Ready);
    rig.settle_on(0);
    rig.assert_shows(0);
    rig.clock.advance(TimeSpan::from_secs(1));
    rig.harness.step();
    assert_eq!((rig.player().position(), rig.player().rate()), (TimeSpan::ZERO, Rate::Paused));
    // Backwards from the start is nothing to play.
    rig.player().set_rate(Rate::Back4);
    assert_eq!(rig.player().state(), PlayerState::Ready);
}

#[test]
fn normal_play_after_two_times_backward_plays_on_from_the_position() {
    let dir = TempDir::new("turn");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let mut rig = Rig::open(&path);
    rig.player().seek(frames(60));
    rig.settle_on(60);
    rig.player().set_rate(Rate::Back2);
    // Half a second at two times back: from frame 60 into the GOP before, at frame 30.
    for _ in 0..15 {
        tick(&mut rig, frames(1));
    }
    rig.assert_shows(30);
    let turned = rig.player().position();
    rig.player().set_rate(Rate::Forward1);
    assert_eq!(rig.player().rate(), Rate::Forward1);
    // One time forward from there: the clock and the clip move together again.
    for _ in 0..10 {
        tick(&mut rig, frames(1));
    }
    assert_eq!(rig.player().position(), turned + frames(1).mul(10));
    rig.assert_shows(40);
}
