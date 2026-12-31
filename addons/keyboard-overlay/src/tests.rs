//! What the add-on says to the app. How a cap is pressed and how it looks is tested with the app's
//! drawing, beside it (`crates/bsp-draw/tests/overlays`).

use backspin::contract::place::Subject;
use backspin::input::{About, Buttons, Input, Key, Moved, Press, Pressed};
use backspin::layer::{Cell, Drawn, Placed};
use backspin::test::{TestApp, clip};

use super::*;

const W: Key = Key(0x11);

/// W is down from 1,000 to 2,000; the wheel turns at 3,000.
fn pressing() -> (About, Input) {
    let press = |at, press| Pressed { at, key: W, press };
    let about = About { has_mouse: true, has_keys: true, ..About::default() };
    let input = Input {
        from: secs(-5),
        to: secs(20),
        keys: vec![press(1000, Press::Down), press(2000, Press::Up)].into(),
        mouse: vec![Moved { at: 3000, x: 0, y: 0, buttons: Buttons::default(), wheel: 1 }].into(),
        ..Input::default()
    };
    (about, input)
}

struct Board {
    app: TestApp<KeyboardOverlay>,
    clip: Clip,
    drawn: Drawn,
}

impl Board {
    fn with((about, input): (About, Input)) -> Self {
        let mut app = TestApp::<KeyboardOverlay>::new();
        let id = app.clip(clip("cs2"));
        app.input(id, about, input);
        let clip = app.library().remove(0);
        let mut drawn = inspector::layer().at_first(1080.0);
        // As the app fills them in: Space's name is empty, it has a sign.
        for piece in &mut drawn.pieces {
            let is_space = board::cap_of(&piece.id) == Some(Cap::Key(board::SPACE));
            piece.label = if is_space { String::new() } else { piece.id.clone() };
        }
        Self { app, clip, drawn }
    }

    fn at(&mut self, at: i64) -> Drawing {
        let (clip, drawn) = (Box::new(self.clip.clone()), Box::new(self.drawn.clone()));
        let frames = Subject::Frames { clip, from: Span(at), step_us: 20_000, count: 1, drawn };
        self.app.frames(frames).remove(0)
    }
}

/// The words of a drawing with their alpha, those in cuts too.
fn words(shapes: &[Shape]) -> Vec<(String, u8)> {
    let mut all = Vec::new();
    for shape in shapes {
        match shape {
            Shape::Word { text, color: Color::Rgba(.., alpha), .. } => {
                all.push((text.clone(), *alpha));
            }
            Shape::Cut { shapes, .. } => all.extend(words(shapes)),
            _ => {}
        }
    }
    all
}

#[test]
fn the_keys_of_the_set_stand_on_the_layer_and_the_pressed_one_is_lit() {
    let mut board = Board::with(pressing());
    let rest = board.at(500);
    // 15 by 5 units of the board, each 4.07 % of a picture 1,080 high.
    let [width, height] = rest.size;
    assert!((height - 5.0 * 43.956).abs() < 0.01 && (width / height - 2.0).abs() < 0.01);
    let labels = words(&rest.shapes);
    assert_eq!(labels.len(), 25, "every key of the left hand but Space, which has a sign");
    assert!(labels.iter().all(|(_, alpha)| *alpha == 184), "all at rest");
    let pressed = words(&board.at(1_500).shapes);
    assert_eq!(pressed.iter().filter(|(_, alpha)| *alpha == 255).count(), 1);
    assert_eq!(words(&board.at(2_500).shapes), labels);
}

#[test]
fn a_press_ramps_and_under_reduced_motion_it_steps() {
    let mut board = Board::with(pressing());
    let lit = |board: &mut Board| words(&board.at(1_030).shapes).len();
    assert_eq!(lit(&mut board), 26, "half filled: its label is there twice");
    board.drawn.is_still = true;
    assert_eq!(lit(&mut board), 25);
}

#[test]
fn a_clip_without_what_the_caps_show_has_no_keyboard() {
    let (about, input) = pressing();
    let mut mouse_only = Board::with((About { has_keys: false, ..about.clone() }, input.clone()));
    assert_eq!(mouse_only.at(1_500), Drawing::default());
    // A cap of the mouse shows from the mouse alone.
    let wheel = Placed { id: "wheel_up".to_owned(), label: String::new(), cell: Cell(0, 0, 4, 2) };
    (mouse_only.drawn.pieces, mouse_only.drawn.grid) = (vec![wheel], [4, 2]);
    let shapes = |board: &mut Board, at| board.at(at).shapes;
    assert_ne!(shapes(&mut mouse_only, 3_055), shapes(&mut mouse_only, 2_500), "a notch");
    let mut none = Board::with((About::default(), input));
    assert_eq!(none.at(1_500), Drawing::default());
}
