//! What the add-on says to the app. How the trail runs and how the pad looks is tested with the app's
//! drawing, beside it (`crates/bsp-draw/tests/overlays`).

use backspin::contract::limits;
use backspin::contract::place::Subject;
use backspin::input::{About, Buttons, Input, Moved};
use backspin::layer::Drawn;
use backspin::test::{TestApp, clip};

use super::*;
use crate::look::{Look, MousePreset, TrailMode};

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
    drawn: Drawn,
}

impl Pads {
    fn with((about, input): (About, Input)) -> Self {
        let mut app = TestApp::<MouseOverlay>::new();
        let id = app.clip(clip("cs2"));
        app.input(id, about, input);
        let clip = app.library().remove(0);
        Self { app, clip, drawn: look::layer().at_first(1080.0) }
    }

    fn wears(&mut self, look: Look) {
        self.drawn.values = backspin::layer::Look::of("", "", &look).values;
    }

    fn frames(&mut self, from: i64, count: u32) -> Vec<Drawing> {
        let (clip, drawn) = (Box::new(self.clip.clone()), Box::new(self.drawn.clone()));
        self.app.frames(Subject::Frames { clip, from: Span(from), step_us: 20_000, count, drawn })
    }

    fn at(&mut self, at: i64) -> Drawing {
        self.frames(at, 1).remove(0)
    }
}

fn line(drawing: &Drawing) -> &[Dot] {
    let ink = drawing.shapes.iter().find_map(|shape| match shape {
        Shape::Ink { points } => Some(points.as_slice()),
        _ => None,
    });
    ink.unwrap_or_default()
}

/// The radii of the click rings.
fn rings(drawing: &Drawing) -> Vec<f32> {
    let ring = |shape: &Shape| match shape {
        Shape::Circle { radius, line: Some(_), .. } => Some(*radius),
        _ => None,
    };
    drawing.shapes.iter().filter_map(ring).collect()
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
fn the_pad_has_the_size_and_the_look_it_is_asked_for() {
    let mut pads = Pads::with(moving());
    let drawing = pads.at(500);
    // The default size on a picture 1,080 high, 22.04 % of it.
    assert!((drawing.size[0] - 238.032).abs() < 1e-3, "{:?}", drawing.size);
    // 501 steps from the middle: a quarter of the pad.
    assert!((head(&drawing)[0] - 238.032 * 0.7505).abs() < 0.01, "{:?}", head(&drawing));
    assert!(matches!(drawing.shapes[0], Shape::Rect { .. }), "its plate");
    pads.wears(MousePreset::Ink.look());
    assert!(matches!(pads.at(500).shapes[0], Shape::Ink { .. }), "no plate, the line's dark edge");
}

#[test]
fn a_click_leaves_a_growing_ring_and_a_still_one_under_reduced_motion() {
    let mut pads = Pads::with(moving());
    let none: [f32; 0] = [];
    assert_eq!(rings(&pads.at(390)), none);
    assert!(rings(&pads.at(410))[0] < rings(&pads.at(500))[0]);
    pads.drawn.is_still = true;
    assert_eq!(rings(&pads.at(410)), [11.0], "half way");
    assert_eq!(rings(&pads.at(500)), [11.0]);
    assert_eq!(rings(&pads.at(710)), none, "300 ms later");
}

#[test]
fn a_frame_is_the_same_whether_it_was_played_to_or_jumped_to() {
    for mode in [TrailMode::Wrap, TrailMode::Pan, TrailMode::Spring] {
        let look = Look { mode, ..Look::default() };
        let mut pads = Pads::with(moving());
        pads.wears(look);
        let played = pads.frames(0, 60);
        let mut jumped = Pads::with(moving());
        jumped.wears(look);
        assert_eq!(jumped.at(1_000), played[50], "{mode:?}");
        assert_eq!(jumped.at(200), played[10], "{mode:?}, backwards");
    }
}

#[test]
fn the_longest_line_is_far_below_what_a_layer_may_hold() {
    // Round and round for as long as a line can be: every millisecond is a point of its own.
    let row = |at: i32| {
        let turn = f64::from(at) / 40.0;
        #[expect(clippy::cast_possible_truncation, reason = "20 steps at most")]
        let [x, y] = [turn.cos(), turn.sin()].map(|along| (along * 20.0) as i16);
        Moved { at, x, y, ..Moved::default() }
    };
    let mouse = (0..6_000).map(row).collect();
    let mut pads = Pads::with((moving().0, Input { mouse, ..moving().1 }));
    pads.wears(Look { mode: TrailMode::Spring, trail_ms: 5_000, ..Look::default() });

    let points = line(&pads.at(5_500)).len();

    assert!((4_000..limits::POINTS / 5).contains(&points), "{points}");
}
