use backspin::contract::place::Subject;
use backspin::input::{About, Buttons, Depth, Input, Key, Moved, Press, Pressed};
use backspin::test::{TestApp, clip};

use super::*;
use crate::look::Preset;

const W: Key = Key(0x11);

/// W is down from 1,000 to 2,000; the wheel turns at 3,000.
fn pressing() -> (About, Input) {
    let press = |at, press| Pressed { at, key: W, press };
    let names = vec![(W, "W".to_owned()), (SPACE, String::new()), (Key(0x2C), "Y".to_owned())];
    let about = About { has_mouse: true, has_keys: true, names, ..About::default() };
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
}

impl Board {
    fn with((about, input): (About, Input)) -> Self {
        let mut app = TestApp::<KeyboardOverlay>::new();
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

    fn at(&mut self, at: i64) -> Drawing {
        let clip = Box::new(self.clip.clone());
        let (size, step_us) = ([1920, 1080], 20_000);
        let mut frames =
            self.app.frames(Subject::Frames { clip, size, from: Span(at), step_us, count: 1 });
        frames.remove(0)
    }
}

/// Every word of a drawing with its colour, those in cuts too.
fn words(shapes: &[Shape]) -> Vec<(String, Color)> {
    let mut all = Vec::new();
    for shape in shapes {
        match shape {
            Shape::Word { text, color, .. } => all.push((text.clone(), *color)),
            Shape::Cut { shapes, .. } => all.extend(words(shapes)),
            _ => {}
        }
    }
    all
}

fn cuts(drawing: &Drawing) -> Vec<([f32; 2], [f32; 2])> {
    let cuts = drawing.shapes.iter().filter_map(|shape| match shape {
        Shape::Cut { at, size, .. } => Some((*at, *size)),
        _ => None,
    });
    cuts.collect()
}

fn color_of(drawing: &Drawing, name: &str) -> Color {
    let all = words(&drawing.shapes);
    all.iter().find(|(own, _)| own == name).unwrap_or_else(|| panic!("no {name}: {all:?}")).1
}

#[test]
fn a_pressed_key_turns_and_comes_back_and_no_key_moves() {
    let mut board = Board::with(pressing());
    let (rest, down, after) = (board.at(500), board.at(1500), board.at(2500));
    assert_eq!(rest, after);
    assert_ne!(color_of(&rest, "W"), color_of(&down, "W"));
    // Half way into the ramp the key is filled half.
    let half = board.at(1030);
    let cuts = cuts(&half);
    assert_eq!(cuts.len(), 2);
    assert!((cuts[0].1[1] - cuts[1].1[1]).abs() < 0.01, "{cuts:?}");
    // The board of the left hand: 40 quarters of 11 pixels wide, five rows high.
    assert_eq!((rest.size, down.size), ([440.0, 220.0], [440.0, 220.0]));
}

#[test]
fn a_key_reads_what_stands_on_it_in_the_clip() {
    let mut board = Board::with(pressing());
    let drawing = board.at(0);
    assert!(words(&drawing.shapes).iter().any(|(own, _)| own == "Y"), "a German board");
}

#[test]
fn a_keyboard_that_measures_shows_how_far_and_what_it_says_wins_over_the_press() {
    let (mut about, mut input) = pressing();
    about.has_depth = true;
    let depth = |at, key, depth| Depth { at, key, depth };
    input.depth =
        vec![depth(0, Depth::LIVE, 1), depth(1000, W, 0x4000), depth(1400, W, 0xFFFF)].into();
    let mut board = Board::with((about, input));
    board.wears(|prefs| prefs.percent = true);
    let quarter = board.at(1200);
    assert!((cuts(&quarter)[1].1[1] - 10.0).abs() < 0.01, "of 40: {:?}", cuts(&quarter));
    assert!(words(&quarter.shapes).iter().any(|(own, _)| own == "25%"));
    assert!(cuts(&board.at(1500)).is_empty(), "all the way down");
}

#[test]
fn the_user_picks_keys_on_the_page_and_the_first_click_makes_the_set_their_own() {
    let mut board = Board::with(pressing());
    board.wears(|prefs| prefs.keys = Keys::Minimal);
    assert_eq!(words(&board.at(0).shapes).len(), 4);
    board.app.addon(|own| own.toggle(Cap::WheelUp));
    board.app.addon(|own| own.toggle(Cap::Key(Key(0x1E))));
    let drawing = board.at(0);
    let own = words(&drawing.shapes).len();
    let arrows = drawing.shapes.iter().filter(|own| matches!(own, Shape::Polygon { .. })).count();
    assert_eq!((own, arrows), (3, 1), "W, S and D, and the wheel");
    // A notch shows although it has no length.
    assert_ne!(board.at(2990), board.at(3040));
    assert_eq!(board.at(2990), board.at(3500));
}

#[test]
fn a_key_the_user_moves_and_names_stands_and_reads_so_over_the_clip() {
    let mut board = Board::with(pressing());
    board.wears(|prefs| prefs.keys = Keys::Minimal);
    let before = board.at(0).size;
    board.app.addon(|own| own.view.set(1));
    let mut page = board.app.settings_page("Key overlay");
    let at = page.parts().iter().find(|part| part.key == "k17").expect("W on the board").at;
    page.places("W", [at[0], 0.0], [8.0, 4.0]);
    let part = page.parts().into_iter().find(|part| part.key == "k17").expect("W still there");
    assert_eq!((part.at, part.size), ([at[0], 0.0], [8.0, 4.0]));
    board.app.addon(|own| {
        own.pick(Picked { key: "k17".into(), is_on: true });
        own.name("Go".into());
    });
    let after = board.at(0);
    assert!(after.size[1] > before[1], "two rows higher: {:?} {before:?}", after.size);
    assert!(words(&after.shapes).iter().any(|(own, _)| own == "Go"));
    board.app.addon(KeyboardOverlay::put_back);
    assert_eq!(board.at(0).size, before);
}

#[test]
fn every_look_draws_every_key_and_what_reaches_beyond_them_has_room() {
    let mut board = Board::with(pressing());
    for look in [Preset::Fill, Preset::Edge, Preset::Rail] {
        board.wears(|prefs| prefs.look = look);
        assert_eq!(words(&board.at(1500).shapes).len(), 25, "26 keys, Space has a sign");
    }
    assert_eq!(board.at(0).size, [456.0, 236.0], "the plate of the last");
    board.wears(|prefs| (prefs.is_own, prefs.glow) = (true, 20));
    let glows =
        |own: &Drawing| own.shapes.iter().filter(|own| matches!(own, Shape::Glow { .. })).count();
    let (rest, down) = (board.at(0), board.at(1500));
    assert_eq!((rest.size, glows(&rest), glows(&down)), ([480.0, 260.0], 0, 1));
}
