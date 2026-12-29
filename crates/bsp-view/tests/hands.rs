//! The whole way of a hand: a pointer on the smallest painter, the core, the add-on, and the view
//! it shows then. No name leads to a node here, only the place it stands at.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![expect(clippy::needless_pass_by_value, reason = "a handler gets what it is about")]

mod painter;

use backspin::contract::view::{Button, HandAt, Keys};
use backspin::prelude::*;
use backspin::test::{Shown, TestApp};
use bsp_view::{Event, Pos};
use painter::Tiny;

const NONE: Keys = Keys { ctrl: false, shift: false, alt: false };
const CTRL: Keys = Keys { ctrl: true, ..NONE };
const LEFT: Button = Button::Left;

#[derive(Default)]
struct Board {
    order: State<Vec<u32>>,
    heard: State<Vec<String>>,
    gain: State<f64>,
    which: State<&'static str>,
}

impl Addon for Board {
    fn setup(app: &mut Setup<Self>) {
        app.page("board", "Board", Self::page);
    }
}

impl Board {
    fn page(&self) -> View {
        match self.which.get() {
            "rows" => self.rows(),
            "looks" => Self::looks(),
            "turned" => self.turned_ones(),
            "map" => Self::map(),
            "words" => {
                let link = piece("20").on_click(Self::said.with("the link"));
                column(text(("Won ", piece("14").strong(), " of ", link)))
            }
            "above" => Self::above(),
            own => panic!("no page is called {own}"),
        }
    }

    fn rows(&self) -> View {
        let one = |id: u32| {
            row((text(format!("row {id}")), button("Play").on_click(Self::said.with("play"))))
                .on(Click, Self::said.with("open"))
                .on(Click.ctrl(), Self::said.with("add"))
                .on(Click.middle(), Self::said.with("queue"))
                .on(DoubleClick, Self::said.with("twice"))
                .on(Hold.ms(500), Self::said.with("held"))
                .on(Drag, Self::dragged.with(id))
        };
        column(each(self.order.get(), |id| *id, one))
    }

    fn looks() -> View {
        let more = flag("more");
        column((
            column((
                text("Match 3"),
                text("Replay").hidden().when(within("card", Hover), Painted::shown),
            ))
            .group("card"),
            button("More").on_click(more.flip()),
            text("14 kills").when(more.is_off(), Roomed::gone).eases(200),
            text("below"),
        ))
    }

    fn turned_ones(&self) -> View {
        let gain = value("gain", self.gain.get(), 0.0..=100.0);
        column((
            range("Gain", &gain, 0.0..=100.0)
                .step(5.0)
                .face(|_| text("a track").width(200.0).height(20.0))
                .on_change(Self::turned),
            text(gain.says("{} %")),
        ))
    }

    fn map() -> View {
        let map = Drawing::new(100.0, 100.0);
        column(drawing(map).width(200.0).height(200.0).area("a", |own| {
            own.rect([0.0, 0.0], [60.0, 60.0])
                .on(Click, Self::placed.with("site a"))
                .area("chest", |own| {
                    own.circle([20.0, 20.0], 10.0).on_click(Self::said.with("chest"))
                })
        }))
    }

    fn above() -> View {
        column((
            button("Menu")
                .opens(&flag("menu"), button("Delete").on_click(Self::said.with("delete")))
                .on_click(flag("menu").flip()),
            text("under it").on(Click, Self::said.with("under")),
        ))
    }

    fn say(&self, what: impl Into<String>) {
        self.heard.update(|own| own.push(what.into()));
    }

    fn said(&self, what: &'static str) {
        self.say(what);
    }

    fn placed(&self, what: &'static str, hand: HandAt) {
        self.say(format!("{what} at {:?}", hand.at));
    }

    fn turned(&self, to: f64) {
        self.say(format!("gain {to}"));
    }

    fn dragged(&self, id: u32, hand: HandAt) {
        if hand.phase == Phase::Start {
            self.order.update(|own| own.reverse());
        }
        self.say(format!("{id} {:?} {:?}", hand.phase, hand.total()));
    }
}

fn app(which: &'static str) -> TestApp<Board> {
    let mut app = TestApp::<Board>::new();
    app.addon(|own| {
        own.which.set(which);
        own.order.set(vec![1, 2, 3]);
        own.gain.set(40.0);
    });
    app
}

/// A page on the painter's screen.
struct Screen<'a> {
    page: Shown<'a, Board>,
    stage: Option<Tiny>,
    /// The add-on answers what it hears.
    answers: bool,
}

impl<'a> Screen<'a> {
    fn new(app: &'a mut TestApp<Board>) -> Self {
        let page = app.page("board");
        let mut own = Self { page, stage: Some(Tiny::default()), answers: true };
        own.frames(2);
        own
    }

    fn stage(&mut self) -> &mut Tiny {
        self.stage.as_mut().unwrap()
    }

    /// The next frame, after what the hand did.
    fn frame(&mut self, events: Vec<Event>) -> &mut Self {
        let mut stage = self.stage.take().unwrap();
        stage.pointer = events.iter().rev().find_map(|own| own.at()).or(stage.pointer);
        stage.events = events;
        let mut stage = stage.next(self.page.tree());
        for (action, value) in stage.takes() {
            self.page.act(action, value);
            stage.answers += u64::from(self.answers);
        }
        self.stage = Some(stage);
        self
    }

    fn frames(&mut self, count: usize) -> &mut Self {
        (0..count).fold(self, |own, _| own.frame(Vec::new()))
    }

    /// So many seconds go by, in frames as they come.
    fn passes(&mut self, seconds: f64) -> &mut Self {
        for _ in 0..10 {
            self.stage().now += seconds / 10.0;
            self.frame(Vec::new());
        }
        self
    }

    fn at(&mut self, words: &str) -> Pos {
        let stage = self.stage();
        stage.at(words).unwrap_or_else(|| panic!("no {words} in {:?}", stage.drawn)).center()
    }

    fn sees(&mut self, words: &str) -> bool {
        self.stage().sees(words)
    }

    fn click(&mut self, at: Pos, button: Button, keys: Keys) -> &mut Self {
        self.frame(vec![Event::Moved(at)]);
        self.frame(vec![Event::Pressed(button, at, keys)]);
        self.frame(vec![Event::Released(button, at, keys)])
    }

    /// Presses here, goes there, and lets go.
    fn drag(&mut self, from: Pos, all: &[Pos]) -> &mut Self {
        self.frame(vec![Event::Pressed(LEFT, from, NONE)]);
        for at in all {
            self.frame(vec![Event::Moved(*at)]);
        }
        let last = *all.last().unwrap();
        self.frame(vec![Event::Released(LEFT, last, NONE)])
    }

    fn key(&mut self, key: &'static str, keys: Keys) -> &mut Self {
        self.stage().keys = vec![(key, keys)];
        self.frame(Vec::new())
    }

    fn heard(&mut self) -> Vec<String> {
        let mut all = Vec::new();
        self.page.outside(|app| app.addon(|own| all = own.heard.take()));
        all
    }
}

fn beside(at: Pos, x: f32, y: f32) -> Pos {
    Pos::new(at.x + x, at.y + y)
}

#[test]
fn each_way_to_press_a_row_is_heard_as_its_own_and_a_button_in_it_keeps_its_click() {
    let mut app = app("rows");
    let mut screen = Screen::new(&mut app);
    let row = screen.at("row 2");
    screen.click(row, LEFT, NONE).passes(1.0);
    assert_eq!(screen.heard(), ["open"]);
    screen.click(row, LEFT, CTRL).passes(1.0);
    screen.click(row, Button::Middle, NONE).passes(1.0);
    assert_eq!(screen.heard(), ["add", "queue"]);
    screen.click(row, LEFT, NONE).click(row, LEFT, NONE).passes(1.0);
    assert_eq!(screen.heard(), ["open", "twice"]);
    screen.frame(vec![Event::Pressed(LEFT, row, NONE)]).passes(0.6);
    screen.frame(vec![Event::Released(LEFT, row, NONE)]);
    assert_eq!(screen.heard(), ["held"], "and letting go of it is no click");

    let play = screen.at("Play");
    screen.click(play, LEFT, NONE).passes(1.0);
    assert_eq!(screen.heard(), ["play"], "the row around it hears nothing");
    screen.click(play, Button::Middle, NONE);
    assert_eq!(screen.heard(), [""; 0]);
}

/// Regression: a drag stayed at the row's place, and another row heard its end as soon as the add-on
/// had put the rows into another order.
#[test]
fn a_drag_is_the_rows_it_began_on_wherever_that_goes() {
    let mut app = app("rows");
    let mut screen = Screen::new(&mut app);
    let row = screen.at("row 1");
    screen.drag(row, &[beside(row, 0.0, 20.0), beside(row, 0.0, 40.0)]);
    let heard = screen.heard();
    assert_eq!(heard.first().map(String::as_str), Some("1 Start [0.0, 0.0]"));
    assert!(heard.last().is_some_and(|own| own.starts_with("1 End")), "{heard:?}");
    assert!(heard.iter().all(|own| own.starts_with('1')), "{heard:?}");
}

#[test]
fn the_middle_of_a_drag_waits_until_the_add_on_has_answered() {
    let mut app = app("rows");
    let mut screen = Screen::new(&mut app);
    screen.answers = false;
    let row = screen.at("row 2");
    let way: Vec<Pos> = (1..=20_u8).map(|own| beside(row, 5.0 * f32::from(own), 0.0)).collect();
    screen.drag(row, &way);
    let heard = screen.heard();
    assert_eq!(heard, ["2 Start [0.0, 0.0]", "2 End [100.0, 0.0]"], "it was busy all the time");
}

#[test]
fn what_the_pointer_shows_moves_nothing_and_what_a_flag_shows_opens_gently() {
    let mut app = app("looks");
    let mut screen = Screen::new(&mut app);
    let (card, more) = (screen.at("Match 3"), screen.at("More"));
    assert!(!screen.sees("Replay"));
    screen.frame(vec![Event::Moved(card)]).passes(1.0);
    assert!(screen.sees("Replay"));
    assert_eq!(screen.at("More"), more, "its place was kept for it");
    screen.frame(vec![Event::Moved(more)]).passes(1.0);
    assert!(!screen.sees("Replay"));

    let below = screen.at("below").y;
    screen.click(more, LEFT, NONE);
    assert_eq!(screen.stage().due, Some(0.0), "it is on its way");
    screen.frames(1).stage().now += 0.1;
    screen.frames(1);
    let half = screen.at("below").y;
    screen.passes(1.0);
    let open = screen.at("below").y;
    assert!(below < half && half < open, "{below} {half} {open}");
    assert!(screen.sees("14 kills"));
    assert_eq!(screen.stage().due, None, "nothing runs at rest");
    screen.click(more, LEFT, NONE).passes(1.0);
    assert_eq!(screen.at("below").y.to_bits(), below.to_bits());
}

#[test]
fn a_range_is_turned_by_the_pointer_the_arrows_and_the_wheel() {
    let mut app = app("turned");
    let mut screen = Screen::new(&mut app);
    assert!(screen.sees("40 %"));
    let track = screen.stage().at("a track").unwrap();
    let at = |part: f32| Pos::new(200.0f32.mul_add(part, track.min.x), track.center().y);
    screen.frame(vec![Event::Pressed(LEFT, at(0.71), NONE)]);
    screen.frames(1);
    assert!(screen.sees("70 %"), "{:?}", screen.stage().drawn);
    screen.frame(vec![Event::Moved(at(3.0))]);
    screen.frame(vec![Event::Released(LEFT, at(3.0), NONE)]).frames(2);
    assert!(screen.sees("100 %"));
    assert_eq!(screen.heard(), ["gain 70", "gain 100"]);

    let under = |(_, rect): &&(_, bsp_view::Rect)| rect.holds(at(0.5));
    let id = screen.stage().reached.iter().find(under).unwrap().0;
    screen.stage().focus = Some(id);
    screen.frames(1).key("ArrowLeft", NONE).key("PageDown", NONE).frames(2);
    assert_eq!(screen.heard(), ["gain 95", "gain 45"]);
    screen.frame(vec![Event::Moved(at(0.5))]);
    screen.frame(vec![Event::Turned([0.0, -1.0], at(0.5), NONE)]).frames(2);
    assert!(screen.sees("50 %"));
    assert_eq!(screen.heard(), ["gain 50"]);
}

#[test]
fn a_part_of_a_drawing_is_pressed_where_it_is_drawn() {
    let mut app = app("map");
    let mut screen = Screen::new(&mut app);
    // Two points to a unit.
    screen.click(Pos::new(40.0, 40.0), LEFT, NONE);
    screen.click(Pos::new(100.0, 40.0), LEFT, NONE);
    screen.click(Pos::new(150.0, 40.0), LEFT, NONE);
    assert_eq!(screen.heard(), ["chest", "site a at [50.0, 20.0]"]);
}

#[test]
fn a_link_among_words_is_pressed_alone() {
    let mut app = app("words");
    let mut screen = Screen::new(&mut app);
    // "Won 14 of 20" in letters of seven points.
    screen.click(Pos::new(20.0, 8.0), LEFT, NONE);
    assert_eq!(screen.heard(), [""; 0]);
    screen.click(Pos::new(75.0, 8.0), LEFT, NONE);
    assert_eq!(screen.heard(), ["the link"]);
}

#[test]
fn what_opens_over_a_view_takes_the_hand_and_the_keyboard_and_gives_them_back() {
    let mut app = app("above");
    let mut screen = Screen::new(&mut app);
    let menu = screen.at("Menu");
    screen.click(menu, LEFT, NONE).frames(2);
    let delete = screen.at("Delete");
    assert!(screen.stage().focus.is_some(), "the keyboard went in");
    screen.click(delete, LEFT, NONE).frames(1);
    assert_eq!(screen.heard(), ["delete"], "nothing of what lies under it");
    screen.click(Pos::new(600.0, 400.0), LEFT, NONE).frames(2);
    assert!(!screen.sees("Delete"), "a press beside it closes it");
    let under = screen.at("under it");
    screen.click(under, LEFT, NONE);
    assert_eq!(screen.heard(), ["under"]);
}

#[test]
fn what_the_add_on_says_anew_takes_the_place_of_what_the_user_made_of_it() {
    let mut app = app("turned");
    let mut screen = Screen::new(&mut app);
    screen.page.outside(|app| app.addon(|own| own.gain.set(65.0)));
    screen.frames(2);
    assert!(screen.sees("65 %"));
}
