use backspin_contract::clip::Span;
use bsp_input::track::Track;
use bsp_input::{Buttons, MouseSample, synthetic};
use mouse_overlay::look::{Backdrop, Look, MousePreset, TrailMode, counts_per_pad};
use mouse_overlay::trail::{
    ClickRing, GRID_STEP, HISTORY_MS, MAX_CROSSINGS, Trail, TrailPoint, build,
};

use crate::{all_of, at, file_of};

/// A track of mouse samples given as time, movement and the buttons held after it.
fn moves(samples: &[(u32, i16, i16, Buttons)]) -> Track {
    let sample = |&(t_ms, dx, dy, buttons)| MouseSample { t_ms, dx, dy, buttons, wheel: 0 };
    Track { end_ms: 60_000, mouse: samples.iter().map(sample).collect(), ..Track::default() }
}

/// The trail of `track` at `at_ms` at 1000 counts per pad.
fn trail(track: &Track, look: &Look, at_ms: u32) -> Trail {
    let mut out = Trail::default();
    build(&mut out, &all_of(track), look, 1000.0, at(at_ms));
    out
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

/// The points' x with whether each starts a new piece.
fn xs(trail: &Trail) -> Vec<(f32, bool)> {
    trail.points.iter().map(|point| (point.position[0], point.jump)).collect()
}

fn same(found: &[(f32, bool)], expected: &[(f32, bool)]) -> bool {
    found.len() == expected.len()
        && found.iter().zip(expected).all(|(a, b)| close(a.0, b.0) && a.1 == b.1)
}

#[test]
fn a_seek_shows_the_frame_that_playing_reaches_in_every_mode() {
    let whole = synthetic::track(12, 9);
    let mut file = file_of(&whole);
    let auto = file.about().reach;
    let whole = all_of(&whole);
    for preset in MousePreset::ALL {
        let look = preset.look();
        let counts = counts_per_pad(&look, auto);
        // Playing: every frame of four seconds into the same buffers, from the track in memory.
        let mut played = Trail::default();
        let mut compared = 0;
        for at_ms in (5000..=9000).step_by(16) {
            build(&mut played, &whole, &look, counts, at(at_ms));
            if ![5320, 6600, 7016, 9000].contains(&at_ms) {
                continue;
            }
            // A seek: only the chunks around the time, into fresh buffers.
            let now = at(at_ms);
            let span = file.between(Span(now - HISTORY_MS), Span(now + 1)).unwrap();
            let mut sought = Trail::default();
            build(&mut sought, &span, &look, counts, now);
            assert_eq!(sought, played, "{preset:?} at {at_ms} ms");
            assert!(sought.points.len() > 2, "{preset:?} at {at_ms} ms draws a line");
            compared += 1;
        }
        assert_eq!(compared, 4);
    }
}

#[test]
fn every_point_lies_on_the_pad_and_the_path_runs_from_its_oldest_point_to_the_cursor() {
    let whole = synthetic::track(10, 4);
    let (auto, whole) = (file_of(&whole).about().reach, all_of(&whole));
    for preset in MousePreset::ALL {
        let look = preset.look();
        let mut out = Trail::default();
        for at_ms in [0, 40, 1700, 1990, 5000, 7777, 9999] {
            build(&mut out, &whole, &look, counts_per_pad(&look, auto), at(at_ms));
            let on_pad = |pos: [f32; 2]| pos.iter().all(|v| (0.0..=1.0).contains(v));
            for point in &out.points {
                assert!(on_pad(point.position), "{preset:?} at {at_ms}: {point:?}");
                assert!((0.0..=1.0).contains(&point.age) && (0.0..=1.0).contains(&point.speed));
            }
            assert!(out.points.windows(2).all(|pair| pair[0].age >= pair[1].age), "oldest first");
            assert!(out.points.first().is_none_or(|point| point.jump), "a piece starts");
            assert!(on_pad(out.head), "{preset:?} at {at_ms}: {:?}", out.head);
            assert!(out.rings.iter().all(|ring| on_pad(ring.position) && ring.age < 1.0));
        }
    }
}

#[test]
fn wrap_ends_the_line_at_an_edge_and_goes_on_at_the_opposite_one() {
    let look = MousePreset::Ink.look();
    // From the centre 0.4 of the pad to the right, twice: over the right edge.
    let right = moves(&[(100, 400, 0, Buttons::NONE), (200, 400, 0, Buttons::NONE)]);
    let found = trail(&right, &look, 250);
    let expected =
        [(0.5, true), (0.9, false), (1.0, false), (0.0, true), (0.3, false), (0.3, false)];
    assert!(same(&xs(&found), &expected), "{:?}", xs(&found));
    assert!(close(found.head[0], 0.3) && close(found.head[1], 0.5), "{:?}", found.head);
    assert!(found.points.iter().all(|point| close(point.position[1], 0.5)));

    // Up and to the left over the corner: one edge after the other.
    let corner = moves(&[(100, -600, -700, Buttons::NONE)]);
    let found = trail(&corner, &look, 100);
    let places: Vec<_> = found.points.iter().map(|point| (point.position, point.jump)).collect();
    // The top edge is crossed first (0.5 of 0.7), then the left one (0.5 of 0.6).
    assert_eq!(places.len(), 6, "{places:?}");
    assert!(close(places[1].0[1], 0.0) && places[2].1 && close(places[2].0[1], 1.0));
    assert!(close(places[3].0[0], 0.0) && places[4].1 && close(places[4].0[0], 1.0));
    assert!(close(found.head[0], 0.9) && close(found.head[1], 0.8), "{:?}", found.head);

    // A movement of many pads in one sample jumps to its end and stays bounded.
    let far = moves(&[(100, 30_000, 0, Buttons::NONE), (101, 30_000, 0, Buttons::NONE)]);
    let found = trail(&far, &look, 101);
    assert!(found.points.len() <= 2 * (2 * MAX_CROSSINGS + 1) + 2, "{}", found.points.len());
}

#[test]
fn pan_keeps_the_cursor_in_the_centre_and_clips_the_path_at_the_pads_edge() {
    let look = Look { mode: TrailMode::Pan, backdrop: Backdrop::Grid, ..MousePreset::Ink.look() };
    let moved = moves(&[(100, 800, 0, Buttons::NONE)]);
    let found = trail(&moved, &look, 150);
    // The path came from 0.8 of the pad to the left: only its last 0.5 is on the pad.
    assert!(same(&xs(&found), &[(0.0, true), (0.5, false), (0.5, false)]), "{:?}", xs(&found));
    assert_eq!(found.head, [0.5, 0.5]);
    // The grid moved 0.8 of the pad to the left: 0.075 short of a whole step of 0.125.
    assert!(close(found.grid[0], 0.075) && close(found.grid[1], 0.0), "{:?}", found.grid);

    let whole = all_of(&synthetic::track(6, 2));
    let mut out = Trail::default();
    for at_ms in [900, 2500, 5999] {
        build(&mut out, &whole, &look, 4000.0, at(at_ms));
        assert_eq!(out.head, [0.5, 0.5]);
        assert_eq!(out.points.last().map(|point| point.position), Some([0.5, 0.5]));
        assert!(out.grid.iter().all(|offset| (0.0..GRID_STEP).contains(offset)), "{:?}", out.grid);
    }
}

#[test]
fn spring_shows_a_flick_as_an_excursion_that_runs_home() {
    let look = MousePreset::Heat.look();
    let flick = moves(&[(100, 300, 0, Buttons::NONE)]);
    assert!(close(trail(&flick, &look, 100).head[0], 0.8));
    // One time constant later the excursion is down to 1/e.
    let later = trail(&flick, &look, 100 + u32::from(look.spring_ms));
    assert!((later.head[0] - (0.5 + 0.3 / std::f32::consts::E)).abs() < 1e-4, "{:?}", later.head);
    // The way home is drawn in steps while the mouse rests.
    assert!(later.points.len() > 20, "{}", later.points.len());
    let after_flick: Vec<f32> =
        later.points.iter().skip_while(|p| p.position[0] < 0.79).map(|p| p.position[0]).collect();
    assert!(after_flick.windows(2).all(|pair| pair[0] >= pair[1]), "{after_flick:?}");
    assert!(close(trail(&flick, &look, 4000).head[0], 0.5), "home");

    // An excursion far beyond the pad is bent and stays on it.
    let far = moves(&[(100, 5000, -5000, Buttons::NONE)]);
    let head = trail(&far, &look, 100).head;
    assert!(head[0] > 0.97 && head[0] <= 0.98 + 1e-6 && head[1] < 0.03 && head[1] >= 0.02 - 1e-6);
}

#[test]
fn a_press_leaves_a_ring_for_300_ms_and_the_held_left_button_marks_the_line() {
    let look = MousePreset::Ink.look();
    let clicks = moves(&[
        (990, 100, 0, Buttons::NONE),
        (1000, 100, 0, Buttons::LEFT),
        (1050, 100, 0, Buttons::LEFT),
        (1100, 0, 0, Buttons::NONE),
        (1200, 0, 0, Buttons::RIGHT),
        (1250, 0, 0, Buttons::NONE),
    ]);
    let pressed = trail(&clicks, &look, 1060);
    assert!(pressed.held);
    let left = ClickRing { position: [0.7, 0.5], age: 0.2, right: false };
    assert!(matches!(pressed.rings.as_slice(), [ring] if close(ring.position[0], left.position[0])
        && close(ring.age, left.age) && !ring.right));
    // The line is marked from the press on.
    let marked: Vec<bool> = pressed.points.iter().map(|point| point.held).collect();
    assert_eq!(marked.iter().filter(|held| **held).count(), 3, "{marked:?}");
    assert!(!marked[0] && marked.last() == Some(&true));

    let both = trail(&clicks, &look, 1290);
    assert!(!both.held);
    assert_eq!(both.rings.iter().map(|ring| ring.right).collect::<Vec<_>>(), [false, true]);
    let right = trail(&clicks, &look, 1300);
    assert!(matches!(right.rings.as_slice(), [ring] if ring.right && close(ring.position[0], 0.8)));
    assert_eq!(trail(&clicks, &look, 1500).rings, []);

    let plain = Look { clicks: false, ..look };
    let found = trail(&clicks, &plain, 1060);
    assert!(found.rings.is_empty() && !found.held && found.points.iter().all(|p| !p.held));
}

#[test]
fn a_track_without_movement_draws_no_line_and_rests_in_the_centre() {
    for preset in MousePreset::ALL {
        let found = trail(&Track::default(), &preset.look(), 3000);
        assert_eq!(found.head, [0.5, 0.5], "{preset:?}");
        assert_eq!(found.rings, []);
        let centred =
            |point: &TrailPoint| close(point.position[0], 0.5) && close(point.position[1], 0.5);
        assert!(found.points.iter().all(centred), "{preset:?}");
    }
}

/// The padding: with an inset of 10 % the line lives in the square from 0.1 to
/// 0.9 of the pad, and the counts per pad cross that square.
#[test]
fn a_padding_keeps_the_trail_inside_it_in_every_mode() {
    let inset = |look: Look| Look { inset: 10, ..look };
    // Wrap: 0.4 of the square to the right twice; the line leaves at 0.9 and comes back at 0.1.
    let wrap = inset(MousePreset::Ink.look());
    let right = moves(&[(100, 400, 0, Buttons::NONE), (200, 400, 0, Buttons::NONE)]);
    let found = trail(&right, &wrap, 250);
    let expected =
        [(0.5, true), (0.82, false), (0.9, false), (0.1, true), (0.34, false), (0.34, false)];
    assert!(same(&xs(&found), &expected), "{:?}", xs(&found));
    assert!(close(found.head[0], 0.34) && close(found.head[1], 0.5), "{:?}", found.head);

    // Pan: the path came from 0.8 of the square to the left and is clipped at 0.1.
    let pan = Look { mode: TrailMode::Pan, backdrop: Backdrop::Grid, ..wrap };
    let found = trail(&moves(&[(100, 800, 0, Buttons::NONE)]), &pan, 150);
    assert!(same(&xs(&found), &[(0.1, true), (0.5, false), (0.5, false)]), "{:?}", xs(&found));
    // The grid moved as far as the path, 0.64 of the pad: 0.11 short of six steps of 0.125.
    assert!(close(found.grid[0], 0.11) && close(found.grid[1], 0.0), "{:?}", found.grid);

    // A click at the square's right edge leaves its ring there.
    let click = moves(&[(100, 400, 0, Buttons::NONE), (110, 0, 0, Buttons::LEFT)]);
    let found = trail(&click, &wrap, 150);
    assert!(matches!(found.rings.as_slice(), [ring] if close(ring.position[0], 0.82)), "{found:?}");

    // Every place in every preset, over a long track: inside the square.
    let whole = synthetic::track(10, 4);
    let (auto, whole) = (file_of(&whole).about().reach, all_of(&whole));
    let within = |pos: [f32; 2]| pos.iter().all(|v| (0.1 - 1e-6..=0.9 + 1e-6).contains(v));
    for preset in MousePreset::ALL {
        let look = inset(preset.look());
        let mut out = Trail::default();
        for at_ms in [40, 1700, 1990, 5000, 7777, 9999] {
            build(&mut out, &whole, &look, counts_per_pad(&look, auto), at(at_ms));
            assert!(out.points.iter().all(|point| within(point.position)), "{preset:?} at {at_ms}");
            assert!(within(out.head), "{preset:?} at {at_ms}: {:?}", out.head);
            assert!(out.rings.iter().all(|ring| within(ring.position)), "{preset:?} at {at_ms}");
        }
    }
}
