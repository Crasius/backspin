use backspin::contract::limits;
use backspin::contract::place::Subject;
use backspin::input::{About, Buttons, Input, Moved};
use backspin::test::{TestApp, clip};

use super::*;
use crate::look::{Mode, Preset};

/// One step to the right each millisecond from 0 to 1 s, 2,000 across the pad; the left button
/// goes down at 400 and up at 600.
fn moving() -> (About, Input) {
    let row = |at: i32| {
        let buttons = if (400..600).contains(&at) { Buttons::LEFT } else { Buttons::default() };
        Moved { at, x: 1, y: 0, buttons, wheel: 0 }
    };
    let about = About { has_mouse: true, reach: 2000, ..About::default() };
    let input = Input {
        from: secs(-5),
        to: secs(20),
        mouse: (0..1000).map(row).collect(),
        ..Input::default()
    };
    (about, input)
}

struct Pads {
    app: TestApp<MouseOverlay>,
    clip: Clip,
}

impl Pads {
    fn with((about, input): (About, Input)) -> Self {
        let mut app = TestApp::<MouseOverlay>::new();
        let id = app.clip(clip("cs2"));
        app.input(id, about, input);
        let clip = app.library().remove(0);
        Self { app, clip }
    }

    fn wears(&mut self, change: impl FnOnce(&mut Prefs)) {
        let mut prefs = <Prefs as Settings>::unchanged();
        change(&mut prefs);
        self.app.settings(&prefs);
    }

    fn frames(&mut self, from: i64, count: u32) -> Vec<Drawing> {
        let clip = Box::new(self.clip.clone());
        let (size, step_us) = ([1920, 1080], 20_000);
        self.app.frames(Subject::Frames { clip, size, from: Span(from), step_us, count })
    }

    fn at(&mut self, at: i64) -> Drawing {
        self.frames(at, 1).remove(0)
    }
}

fn line(drawing: &Drawing) -> &[Dot] {
    let ink = drawing.shapes.iter().find_map(|shape| match shape {
        Shape::Ink { points, .. } => Some(points.as_slice()),
        _ => None,
    });
    ink.unwrap_or_default()
}

fn rings(drawing: &Drawing) -> usize {
    drawing.shapes.iter().filter(|own| matches!(own, Shape::Circle { line: Some(_), .. })).count()
}

fn head(drawing: &Drawing) -> [f32; 2] {
    match drawing.shapes.last() {
        Some(Shape::Circle { at, .. }) => *at,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_clip_without_a_mouse_shows_nothing() {
    let mut pads = Pads::with((About::default(), Input::default()));
    assert_eq!(pads.at(500), Drawing::default());
}

#[test]
fn the_line_follows_the_mouse_and_fades_to_its_tail() {
    let mut pads = Pads::with(moving());
    let drawing = pads.at(500);
    assert_eq!(drawing.size, [238.0, 238.0]);
    // 501 steps from the middle: a quarter of the pad.
    assert!((head(&drawing)[0] - 238.0 * 0.7505).abs() < 0.01, "{:?}", head(&drawing));
    let line = line(&drawing);
    assert!((20..=70).contains(&line.len()), "no point one could not see: {}", line.len());
    assert!(line.is_sorted_by_key(|dot| dot.color[3]));
    // After 900 ms the line of a mouse that rests has no length.
    let rested = pads.at(2_000);
    let [x, y] = head(&rested);
    assert!(self::line(&rested).iter().all(|dot| (dot.at[0] - x).hypot(dot.at[1] - y) < 0.01));
}

#[test]
fn a_click_leaves_a_ring_and_colours_the_line_while_it_lasts() {
    let mut pads = Pads::with(moving());
    assert_eq!(rings(&pads.at(390)), 0);
    let held = pads.at(500);
    assert_eq!(rings(&held), 1);
    let (before, after) = (line(&held)[0], line(&held)[line(&held).len() - 1]);
    assert_ne!(before.color[..3], after.color[..3]);
    assert_eq!(rings(&pads.at(710)), 0, "300 ms later");
}

#[test]
fn a_frame_is_the_same_whether_it_was_played_to_or_jumped_to() {
    for mode in [Mode::Wrap, Mode::Pan, Mode::Spring] {
        let mut pads = Pads::with(moving());
        pads.wears(|prefs| (prefs.is_own, prefs.mode) = (true, mode));
        let played = pads.frames(0, 60);
        let mut jumped = Pads::with(moving());
        jumped.wears(|prefs| (prefs.is_own, prefs.mode) = (true, mode));
        assert_eq!(jumped.at(1_000), played[50], "{mode:?}");
        assert_eq!(jumped.at(200), played[10], "{mode:?}, backwards");
    }
}

#[test]
fn what_leaves_the_pad_comes_back_wrapped_stays_in_the_middle_or_springs_back() {
    let mut pads = Pads::with(moving());
    let middle = 119.0;
    // 1,000 steps across a pad of 600.
    let mut at = |mode| {
        pads.wears(|prefs| {
            (prefs.is_own, prefs.mode, prefs.fits, prefs.counts) = (true, mode, false, 600);
        });
        pads.at(1_100)
    };
    let lines = |drawing: &Drawing| {
        drawing.shapes.iter().filter(|own| matches!(own, Shape::Ink { .. })).count()
    };
    let (wrap, pan, spring) = (at(Mode::Wrap), at(Mode::Pan), at(Mode::Spring));
    // The last 900 ms go from 0.83 to 2.17 pads.
    assert_eq!(lines(&wrap), 3, "over the edge twice");
    assert_eq!(head(&pan), [middle, middle]);
    assert!(line(&pan)[0].at[0] < 1.0, "the way is cut at the edge: {:?}", line(&pan)[0]);
    assert!(head(&spring)[0] > middle && head(&spring)[0] < 238.0);
    let rested = pads.at(4_000);
    assert!((head(&rested)[0] - middle).abs() < 1.0, "home again");
}

#[test]
fn a_look_has_its_own_colours_and_the_users_details_replace_it() {
    let mut pads = Pads::with(moving());
    pads.wears(|prefs| prefs.look = Preset::Ink);
    let ink = pads.at(300);
    assert!(matches!(ink.shapes[0], Shape::Ink { edge: Some(_), .. }), "no plate, so an edge");
    pads.wears(|prefs| prefs.is_own = true);
    assert!(matches!(pads.at(300).shapes[0], Shape::Rect { .. }));
}

#[test]
fn the_longest_line_is_far_below_what_a_layer_may_hold() {
    // Round and round for as long as a line can be: every millisecond is a point of its own.
    let row = |at: i32| {
        let turn = f64::from(at) / 40.0;
        #[expect(clippy::cast_possible_truncation, reason = "20 steps at most")]
        let [x, y] = [turn.cos(), turn.sin()].map(|own| (own * 20.0) as i16);
        Moved { at, x, y, ..Moved::default() }
    };
    let mouse = (0..6_000).map(row).collect();
    let mut pads = Pads::with((moving().0, Input { mouse, ..moving().1 }));
    pads.wears(|prefs| (prefs.is_own, prefs.mode, prefs.trail) = (true, Mode::Spring, 5_000));

    let points = line(&pads.at(5_500)).len();

    assert!((4_000..limits::POINTS / 5).contains(&points), "{points}");
}
