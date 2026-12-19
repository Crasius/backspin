use std::io::Cursor;

use bsp_model::clip::overlay::KeyPos;

use super::*;
use crate::file::{self, ChunkIndex};
use crate::look::RAMP_MS;
use crate::sample::{DepthSample, KeySample};
use crate::synthetic::{self, caps};

fn states(track: &Track, caps: &[CapKey], at_ms: u32) -> Vec<CapState> {
    let mut out = Vec::new();
    state(&mut out, track, caps, RAMP_MS, at_ms);
    out
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

/// Whether the cap looks idle, and whether it looks fully pressed.
fn idle(cap: &CapState) -> bool {
    cap.press < 1e-6
}

fn full(cap: &CapState) -> bool {
    cap.press > 1.0 - 1e-6
}

fn key(t_ms: u32, key: KeyPos, state: KeyState) -> KeySample {
    KeySample { t_ms, key, vkey: 0, state }
}

fn mouse(t_ms: u32, buttons: Buttons, wheel: i8) -> MouseSample {
    MouseSample { t_ms, dx: 0, dy: 0, buttons, wheel }
}

/// The caps with their press and their depth: a clip with live depth.
#[test]
fn the_caps_at_a_seek_are_the_caps_that_playing_reaches() {
    let whole = synthetic::track_with_depth(12, 9);
    let bytes = file::write(Vec::new(), synthetic::header(&whole), &whole).unwrap();
    let mut src = Cursor::new(&bytes);
    let index = ChunkIndex::scan(&mut src).unwrap();
    let caps = caps();
    // Playing: every frame into the same buffer, from the track in memory.
    let mut played = Vec::new();
    let (mut compared, mut pressed, mut moving, mut part_way) = (0, 0, 0, 0);
    for at_ms in (1000..=11_000).step_by(16) {
        state(&mut played, &whole, &caps, RAMP_MS, at_ms);
        if at_ms % 400 != 200 {
            continue;
        }
        // A seek: only the chunks around the time. A second back is all a cap needs.
        let mut span = Track::default();
        index.load(&mut src, at_ms - u32::from(SETTLED_MS), at_ms + 1, &mut span).unwrap();
        assert_eq!(states(&span, &caps, at_ms), played, "at {at_ms} ms");
        compared += 1;
        pressed += played.iter().filter(|cap| cap.down).count();
        moving += played.iter().filter(|cap| cap.press > 0.0 && cap.press < 1.0).count();
        let part = |cap: &&CapState| cap.live && cap.depth > 0.05 && cap.depth < 0.95;
        part_way += played.iter().filter(part).count();
    }
    assert_eq!(compared, 26);
    assert!(pressed > 20 && moving > 0, "{pressed} caps down, {moving} in their ramp");
    // Shift is held at 40 % all along; W and A are part-way at some of the times.
    assert!(part_way > 26, "{part_way} caps part-way down");
    let keys = played.iter().zip(&caps).filter(|(_, key)| matches!(key, CapKey::Key(_)));
    assert!(keys.clone().count() == 26 && keys.clone().all(|(cap, _)| cap.live));
    let buttons = played.iter().zip(&caps).filter(|(_, key)| matches!(key, CapKey::Mouse(_)));
    assert!(buttons.clone().count() == 7 && buttons.clone().all(|(cap, _)| !cap.live));
}

#[test]
fn a_caps_depth_is_the_keyboards_last_value_where_it_is_live_and_the_press_where_it_is_not() {
    let depth = |t_ms, key, depth| DepthSample { t_ms, key, depth };
    let track = Track {
        end_ms: 10_000,
        buttons: Buttons::LEFT,
        keys_recorded: true,
        keys: vec![key(150, KeyPos::W, KeyState::Down)],
        depth_recorded: true,
        depth: vec![
            DepthSample::mark(50, true),
            depth(90, KeyPos::W, 13_107),
            depth(200, KeyPos::W, 65_535),
            // A is half way down and the game has no press of it.
            depth(300, KeyPos::A, 32_768),
            depth(1000, KeyPos::W, 0),
            depth(1000, KeyPos::A, 0),
            DepthSample::mark(1000, false),
        ],
        ..Track::default()
    };
    let caps = [CapKey::Key(KeyPos::W), CapKey::Key(KeyPos::A), CapKey::Mouse(MouseCap::Left)];
    let at = |at_ms| states(&track, &caps, at_ms);

    // Before the keyboard's first report the depth is the press.
    let [w, _, left] = at(40)[..] else { panic!("three caps") };
    assert!(!w.live && near(w.depth, 0.0) && near(w.press, 0.0));
    assert!(!left.live && near(left.depth, 1.0), "a mouse button is full or empty");
    // Live: the last sample at or before the time, with no smoothing; the game has no press.
    let [w, a, left] = at(90)[..] else { panic!("three caps") };
    assert!(w.live && near(w.depth, 0.2) && !w.down && near(w.press, 0.0), "{w:?}");
    assert!(a.live && near(a.depth, 0.0) && !left.live);
    assert!(near(at(89)[0].depth, 0.0) && near(at(199)[0].depth, 0.2));
    let [w, a, _] = at(300)[..] else { panic!("three caps") };
    assert!(w.down && near(w.depth, 1.0) && near(a.depth, 0.5) && !a.down, "{w:?} {a:?}");
    // The keyboard is lost while W is still down: the cap is full, from the key track.
    let [w, a, _] = at(1000)[..] else { panic!("three caps") };
    assert!(!w.live && w.down && near(w.depth, 1.0) && near(a.depth, 0.0));

    // A clip without a depth track draws the same samples from the key track alone.
    let plain = Track { depth_recorded: false, ..track.clone() };
    let [w, a, _] = states(&plain, &caps, 300)[..] else { panic!("three caps") };
    assert!(!w.live && near(w.depth, 1.0) && !a.live && near(a.depth, 0.0));
    // A span that starts inside the live time knows its depths.
    let mut inside = track;
    inside.crop(400, 10_000);
    let [w, a, _] = states(&inside, &caps, 500)[..] else { panic!("three caps") };
    assert!(w.live && near(w.depth, 1.0) && near(a.depth, 0.5));
}

#[test]
fn a_cap_knows_whether_it_is_down_and_how_long_ago_it_changed() {
    let track = Track {
        end_ms: 10_000,
        held: vec![KeyPos::LEFT_SHIFT],
        keys_recorded: true,
        keys: vec![
            key(100, KeyPos::W, KeyState::Down),
            key(300, KeyPos::W, KeyState::Up),
            // A key that is no cap changes nothing.
            key(310, KeyPos::T, KeyState::Down),
            key(2000, KeyPos::LEFT_SHIFT, KeyState::Up),
        ],
        ..Track::default()
    };
    let caps = [CapKey::Key(KeyPos::W), CapKey::Key(KeyPos::LEFT_SHIFT), CapKey::Key(KeyPos::A)];
    let at = |at_ms| states(&track, &caps, at_ms);
    let settled = |down| CapState { down, ..CapState::SETTLED };

    let [w, shift, a] = at(130)[..] else { panic!("three caps") };
    assert_eq!((w.down, w.since_down_ms, w.since_up_ms), (true, 30, SETTLED_MS));
    assert!(near(w.press, 0.5), "half way in after 30 of 60 ms: {}", w.press);
    assert!(near(w.depth, w.press) && !w.live, "without live depth the depth is the press");
    // Held since before the span: down and settled.
    assert_eq!(shift, CapState { press: 1.0, depth: 1.0, ..settled(true) });
    assert_eq!(a, settled(false));

    let [w, ..] = at(100)[..] else { panic!("three caps") };
    assert_eq!((w.down, w.since_down_ms), (true, 0), "the sample at the time drawn counts");
    assert!(!at(99)[0].down);

    let [w, ..] = at(330)[..] else { panic!("three caps") };
    assert_eq!((w.down, w.since_down_ms, w.since_up_ms), (false, 230, 30));
    assert!(near(w.press, 0.5), "half way out after 30 of 60 ms");
    assert_eq!(at(5000), [settled(false); 3], "long after, everything rests");
    assert_eq!(at(2000)[1].since_up_ms, 0);
}

#[test]
fn the_mouses_caps_follow_its_buttons_and_flash_on_a_wheel_notch() {
    let track = Track {
        end_ms: 10_000,
        buttons: Buttons::RIGHT,
        mouse: vec![
            mouse(1000, Buttons::RIGHT.with(Buttons::LEFT), 0),
            mouse(1100, Buttons::LEFT, 0),
            mouse(1200, Buttons::LEFT, 1),
            mouse(1210, Buttons::NONE, -2),
            mouse(1300, Buttons::X2, 0),
        ],
        ..Track::default()
    };
    let caps: Vec<CapKey> = MouseCap::ALL.into_iter().map(CapKey::Mouse).collect();
    let at = |at_ms| states(&track, &caps, at_ms);
    let [left, right, middle, x1, x2, up, down] = at(1205)[..] else { panic!("seven caps") };
    assert_eq!((left.down, left.since_down_ms), (true, 205));
    assert_eq!((right.down, right.since_up_ms), (false, 105));
    assert!(!middle.down && !x1.down && !x2.down && idle(&middle));
    // The notch is a press of no length: it shows for the least time a press shows.
    assert_eq!((up.down, up.since_down_ms, up.since_up_ms), (false, 5, 5));
    assert!(up.press > 0.0 && idle(&down));

    assert!(at(900)[1].down && full(&at(900)[1]), "held since before the span");
    let [.., up, down] = at(1280)[..] else { panic!("seven caps") };
    assert!(up.press > 0.0 && down.press > up.press, "both fade, the later one less far");
    let [left, .., x2, _, _] = at(1320)[..] else { panic!("seven caps") };
    assert_eq!((left.down, left.since_up_ms, x2.down, x2.since_down_ms), (false, 110, true, 20));
    assert!(idle(&at(1600)[5]) && idle(&at(1600)[6]));
    // Far from any change only the buttons held matter.
    let late = at(9000);
    assert!(late[4].down && full(&late[4]));
    assert_eq!(late.iter().filter(|cap| cap.down).count(), 1);
}

#[test]
fn while_the_typing_guard_holds_the_caps_are_idle_and_the_editor_can_say_why() {
    let track = Track {
        end_ms: 10_000,
        keys_recorded: true,
        keys: vec![
            key(500, KeyPos::W, KeyState::Down),
            key(1000, KeyPos::W, KeyState::Up),
            KeySample::mark(1000, KeyState::GuardStart),
            KeySample::mark(4000, KeyState::GuardEnd),
            key(4000, KeyPos::W, KeyState::Down),
        ],
        ..Track::default()
    };
    let caps = [CapKey::Key(KeyPos::W)];
    assert!(states(&track, &caps, 900)[0].down && !guarded(&track, 900));
    assert!(!states(&track, &caps, 2500)[0].down && guarded(&track, 2500));
    assert!(guarded(&track, 1000) && !guarded(&track, 4000));
    assert!(states(&track, &caps, 4000)[0].down);
    // A span that starts inside the guard knows it.
    let mut inside = track;
    inside.crop(2000, 10_000);
    assert!(guarded(&inside, 2000) && !guarded(&inside, 4500));
}
